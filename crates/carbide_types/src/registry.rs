use crate::error::TypeError;
use crate::kind::{EnumDef, NewTypeDef, PrimitiveType, StructDef, TypeKind};
use crate::name::TypeName;
use crate::type_id::TypeId;
use smol_str::SmolStr;
use std::collections::HashMap;
use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};

/// Every table of the registry. They are kept consistent with each other, so they are only ever
/// changed together, by a method that runs under the registry's single write lock.
struct RegistryState {
    types: HashMap<TypeId, Arc<TypeKind>>,
    named_types: HashMap<TypeName, TypeId>,
    interned_types: HashMap<TypeKind, TypeId>,
    next_type_id: u32,
}

impl RegistryState {
    fn new() -> Self {
        let mut state: Self = Self {
            types: HashMap::new(),
            named_types: HashMap::new(),
            interned_types: HashMap::new(),
            next_type_id: TypeId::FIRST_DYNAMIC,
        };
        for primitive_type in PrimitiveType::ALL {
            state.insert_primitive(primitive_type);
        }
        state
    }

    fn insert_primitive(&mut self, primitive_type: PrimitiveType) {
        let type_id: TypeId = primitive_type.type_id();
        self.types
            .insert(type_id, Arc::new(TypeKind::Primitive(primitive_type)));
        self.named_types.insert(TypeName::new(primitive_type.name()), type_id);
    }

    fn allocate_type_id(&mut self) -> TypeId {
        let type_id: TypeId = TypeId::new(self.next_type_id);
        self.next_type_id += 1;
        type_id
    }

    /// Registers a named type. Fails, leaving the registry unchanged, if the name is taken.
    ///
    /// A type can only refer to types that already exist, because only the registry creates
    /// `TypeId`s. A type can therefore never contain itself.
    fn insert_named_type(&mut self, type_name: TypeName, type_kind: TypeKind) -> Result<TypeId, TypeError> {
        if self.named_types.contains_key(&type_name) {
            return Err(TypeError::TypeNameAlreadyRegistered(type_name));
        }
        let assigned_type_id: TypeId = self.allocate_type_id();
        self.types.insert(assigned_type_id, Arc::new(type_kind));
        self.named_types.insert(type_name, assigned_type_id);
        Ok(assigned_type_id)
    }

    /// Returns the `TypeId` of the structurally identified `type_kind`, registering it first if it is new.
    fn intern(&mut self, type_kind: TypeKind) -> TypeId {
        if let Some(&existing_type_id) = self.interned_types.get(&type_kind) {
            return existing_type_id;
        }
        let assigned_type_id: TypeId = self.allocate_type_id();
        self.types.insert(assigned_type_id, Arc::new(type_kind.clone()));
        self.interned_types.insert(type_kind, assigned_type_id);
        assigned_type_id
    }

    fn render_type_name(&self, type_identifier: TypeId) -> Option<SmolStr> {
        let rendered: String = match &**self.types.get(&type_identifier)? {
            TypeKind::Primitive(primitive_type) => primitive_type.name().to_string(),
            TypeKind::NewType(definition) => definition.name().to_string(),
            TypeKind::Struct(definition) => definition.name().to_string(),
            TypeKind::Enum(definition) => definition.name().to_string(),
            TypeKind::List(element_id) => self.render_applied("List", &[*element_id])?,
            TypeKind::Map(key_id, value_id) => self.render_applied("Map", &[*key_id, *value_id])?,
            TypeKind::Set(element_id) => self.render_applied("Set", &[*element_id])?,
            TypeKind::Option(element_id) => self.render_applied("Option", &[*element_id])?,
        };
        Some(SmolStr::new(rendered))
    }

    fn render_applied(&self, constructor: &str, argument_ids: &[TypeId]) -> Option<String> {
        let mut rendered: String = format!("({constructor}");
        for &argument_id in argument_ids {
            rendered.push(' ');
            rendered.push_str(self.render_type_name(argument_id)?.as_str());
        }
        rendered.push(')');
        Some(rendered)
    }
}

/// The set of all types known to a program.
///
/// All state lives behind one lock, and every method holds it for its whole operation, so a
/// check and the change that depends on it can never be separated by another thread.
pub struct TypeRegistry {
    state: RwLock<RegistryState>,
}

impl TypeRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: RwLock::new(RegistryState::new()),
        }
    }

    fn read(&self) -> RwLockReadGuard<'_, RegistryState> {
        self.state.read().expect("registry lock poisoned")
    }

    fn write(&self) -> RwLockWriteGuard<'_, RegistryState> {
        self.state.write().expect("registry lock poisoned")
    }

    pub fn register_struct(&self, struct_definition: StructDef) -> Result<TypeId, TypeError> {
        let struct_name: TypeName = TypeName::from(struct_definition.name());
        self.write()
            .insert_named_type(struct_name, TypeKind::Struct(struct_definition))
    }

    pub fn register_new_type(&self, new_type_definition: NewTypeDef) -> Result<TypeId, TypeError> {
        let new_type_name: TypeName = TypeName::from(new_type_definition.name());
        self.write()
            .insert_named_type(new_type_name, TypeKind::NewType(new_type_definition))
    }

    pub fn register_enum(&self, enum_definition: EnumDef) -> Result<TypeId, TypeError> {
        let enum_name: TypeName = TypeName::from(enum_definition.name());
        self.write()
            .insert_named_type(enum_name, TypeKind::Enum(enum_definition))
    }

    pub fn get_or_register_list(&self, element_type_id: TypeId) -> TypeId {
        self.get_or_register(TypeKind::List(element_type_id))
    }

    pub fn get_or_register_option(&self, element_type_id: TypeId) -> TypeId {
        self.get_or_register(TypeKind::Option(element_type_id))
    }

    pub fn get_or_register_map(&self, key_type_id: TypeId, value_type_id: TypeId) -> TypeId {
        self.get_or_register(TypeKind::Map(key_type_id, value_type_id))
    }

    pub fn get_or_register_set(&self, element_type_id: TypeId) -> TypeId {
        self.get_or_register(TypeKind::Set(element_type_id))
    }

    // Interning is a get-or-insert, so the read lock only serves to skip the write lock when the type
    // already exists. `intern` looks again under the write lock, because another thread may have
    // registered the type in between.
    fn get_or_register(&self, type_kind: TypeKind) -> TypeId {
        if let Some(&existing_type_id) = self.read().interned_types.get(&type_kind) {
            return existing_type_id;
        }
        self.write().intern(type_kind)
    }

    #[must_use]
    pub fn find_type_id(&self, name: &str) -> Option<TypeId> {
        self.read().named_types.get(&TypeName::new(name)).copied()
    }

    #[must_use]
    pub fn get_kind(&self, type_id: TypeId) -> Option<Arc<TypeKind>> {
        self.read().types.get(&type_id).map(Arc::clone)
    }

    /// How source text writes `type_identifier`, or `None` if the registry does not know it.
    #[must_use]
    pub fn type_name(&self, type_identifier: TypeId) -> Option<SmolStr> {
        let state: RwLockReadGuard<'_, RegistryState> = self.read();
        state.render_type_name(type_identifier)
    }

    #[must_use]
    pub fn contains_type_id(&self, type_id: TypeId) -> bool {
        self.read().types.contains_key(&type_id)
    }
}

impl Default for TypeRegistry {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kind::{FieldDef, VariantDef};
    use crate::name::{EnumName, FieldName, NewTypeName, StructName, VariantName};
    use std::collections::HashSet;
    use std::sync::Arc;
    use std::thread;

    #[test]
    fn test_type_names() {
        let registry: TypeRegistry = TypeRegistry::new();
        let point: TypeId = registry.register_struct(StructDef::new("Point", Vec::new())).unwrap();
        let shape: TypeId = registry.register_enum(EnumDef::new("Shape", Vec::new())).unwrap();
        let user_id: TypeId = registry
            .register_new_type(NewTypeDef::new("UserId", TypeId::STRING))
            .unwrap();
        let list: TypeId = registry.get_or_register_list(shape);
        let option: TypeId = registry.get_or_register_option(user_id);
        let map: TypeId = registry.get_or_register_map(TypeId::STRING, list);
        let set: TypeId = registry.get_or_register_set(TypeId::UNIT);
        let expected: Vec<(TypeId, &str)> = vec![
            (TypeId::F64, "Float64"),
            (point, "Point"),
            (shape, "Shape"),
            (user_id, "UserId"),
            (list, "(List Shape)"),
            (option, "(Option UserId)"),
            (map, "(Map String (List Shape))"),
            (set, "(Set ())"),
        ];
        for (type_identifier, name) in expected {
            assert_eq!(registry.type_name(type_identifier), Some(SmolStr::new(name)));
        }

        let other_registry: TypeRegistry = TypeRegistry::new();
        let mut foreign: TypeId = TypeId::UNIT;
        for index in 0..32 {
            foreign = other_registry
                .register_struct(StructDef::new(SmolStr::new(format!("Foreign{index}")), Vec::new()))
                .unwrap();
        }
        assert_eq!(registry.type_name(foreign), None);
        let dangling: TypeId = registry.get_or_register_list(foreign);
        assert_eq!(registry.type_name(dangling), None);
    }

    #[test]
    fn test_primitive_initialization() {
        let registry: TypeRegistry = TypeRegistry::new();
        assert_eq!(registry.find_type_id("Bool"), Some(TypeId::BOOL));
        assert_eq!(registry.find_type_id("Float64"), Some(TypeId::F64));
        assert_eq!(registry.find_type_id("String"), Some(TypeId::STRING));
        assert!(registry.contains_type_id(TypeId::BOOL));
    }

    #[test]
    fn test_register_struct_cardinality() {
        let registry: TypeRegistry = TypeRegistry::new();

        let empty_struct: StructDef = StructDef::new(StructName::new("EmptyUnit"), Vec::new());
        let empty_id: TypeId = registry.register_struct(empty_struct).unwrap();
        assert!(matches!(
            registry.get_kind(empty_id).as_deref(),
            Some(TypeKind::Struct(_))
        ));

        let single_field_struct: StructDef = StructDef::new(
            StructName::new("Label"),
            vec![FieldDef::new(FieldName::new("text"), TypeId::STRING)],
        );
        let single_field_id: TypeId = registry.register_struct(single_field_struct).unwrap();
        assert_ne!(single_field_id, empty_id);

        let point_struct: StructDef = StructDef::new(
            StructName::new("Point3D"),
            vec![
                FieldDef::new(FieldName::new("x"), TypeId::F64),
                FieldDef::new(FieldName::new("y"), TypeId::F64),
                FieldDef::new(FieldName::new("z"), TypeId::F64),
            ],
        );
        let point_id: TypeId = registry.register_struct(point_struct).unwrap();
        assert_ne!(point_id, single_field_id);
    }

    #[test]
    fn test_register_nested_new_types() {
        let registry: TypeRegistry = TypeRegistry::new();

        let uuid_id: TypeId = registry
            .register_new_type(NewTypeDef::new("Uuid", TypeId::STRING))
            .unwrap();
        let user_id: TypeId = registry.register_new_type(NewTypeDef::new("UserId", uuid_id)).unwrap();

        assert_ne!(uuid_id, TypeId::STRING);
        assert_ne!(uuid_id, user_id);
        assert_eq!(registry.find_type_id("UserId"), Some(user_id));
        assert_eq!(
            registry.get_kind(user_id).as_deref(),
            Some(&TypeKind::NewType(NewTypeDef::new(NewTypeName::new("UserId"), uuid_id)))
        );
    }

    #[test]
    fn test_new_type_errors() {
        let registry: TypeRegistry = TypeRegistry::new();

        let duplicate: TypeError = registry
            .register_new_type(NewTypeDef::new("Bool", TypeId::STRING))
            .unwrap_err();
        assert_eq!(duplicate, TypeError::TypeNameAlreadyRegistered(TypeName::new("Bool")));
    }

    #[test]
    fn test_duplicate_type_name_error() {
        let registry: TypeRegistry = TypeRegistry::new();
        let first_struct: StructDef = StructDef::new(
            StructName::new("Point"),
            vec![FieldDef::new(FieldName::new("x"), TypeId::F64)],
        );
        let duplicate_struct: StructDef = StructDef::new(
            StructName::new("Point"),
            vec![FieldDef::new(FieldName::new("y"), TypeId::F64)],
        );

        assert!(registry.register_struct(first_struct).is_ok());
        let error: TypeError = registry.register_struct(duplicate_struct).unwrap_err();
        assert_eq!(error, TypeError::TypeNameAlreadyRegistered(TypeName::new("Point")));
    }

    #[test]
    fn test_duplicate_enum_name_error() {
        let registry: TypeRegistry = TypeRegistry::new();
        let first_enum: EnumDef = EnumDef::new(EnumName::new("Status"), Vec::new());
        let duplicate_enum: EnumDef = EnumDef::new(EnumName::new("Status"), Vec::new());

        assert!(registry.register_enum(first_enum).is_ok());
        let error: TypeError = registry.register_enum(duplicate_enum).unwrap_err();
        assert_eq!(error, TypeError::TypeNameAlreadyRegistered(TypeName::new("Status")));
    }

    #[test]
    fn test_register_enum_cardinality() {
        let registry: TypeRegistry = TypeRegistry::new();

        let enum_def: EnumDef = EnumDef::new(
            EnumName::new("Shape"),
            vec![
                VariantDef::new(VariantName::new("Point"), Vec::new()),
                VariantDef::new(VariantName::new("Circle"), vec![TypeId::F64]),
                VariantDef::new(VariantName::new("Rectangle"), vec![TypeId::F64, TypeId::F64]),
            ],
        );

        let enum_id: TypeId = registry.register_enum(enum_def.clone()).unwrap();
        let kind: Arc<TypeKind> = registry.get_kind(enum_id).unwrap();
        assert_eq!(*kind, TypeKind::Enum(enum_def));
    }

    #[test]
    fn test_concurrent_registration_of_one_name_succeeds_once() {
        const THREAD_COUNT: usize = 8;
        let registry: Arc<TypeRegistry> = Arc::new(TypeRegistry::new());
        let handles: Vec<thread::JoinHandle<Result<TypeId, TypeError>>> = (0..THREAD_COUNT)
            .map(|_| {
                let registry: Arc<TypeRegistry> = Arc::clone(&registry);
                thread::spawn(move || registry.register_new_type(NewTypeDef::new("Shared", TypeId::STRING)))
            })
            .collect();
        let results: Vec<Result<TypeId, TypeError>> =
            handles.into_iter().map(|handle| handle.join().unwrap()).collect();
        let successes: Vec<&TypeId> = results.iter().filter_map(|result| result.as_ref().ok()).collect();
        assert_eq!(successes.len(), 1);
        assert_eq!(registry.find_type_id("Shared"), Some(*successes[0]));
        let failures: usize = results.iter().filter(|result| result.is_err()).count();
        assert_eq!(failures, THREAD_COUNT - 1);
    }

    #[test]
    fn test_type_registry_default() {
        let registry: TypeRegistry = TypeRegistry::default();
        assert!(registry.contains_type_id(TypeId::BOOL));
    }

    #[test]
    fn test_container_interning_cardinality() {
        let registry: TypeRegistry = TypeRegistry::new();

        let list_of_float: TypeId = registry.get_or_register_list(TypeId::F64);
        let list_of_float_again: TypeId = registry.get_or_register_list(TypeId::F64);
        let list_of_bool: TypeId = registry.get_or_register_list(TypeId::BOOL);
        let set_of_float: TypeId = registry.get_or_register_set(TypeId::F64);
        let option_of_float: TypeId = registry.get_or_register_option(TypeId::F64);
        let map_of_string_to_int: TypeId = registry.get_or_register_map(TypeId::STRING, TypeId::I32);
        let map_of_int_to_string: TypeId = registry.get_or_register_map(TypeId::I32, TypeId::STRING);

        assert_eq!(list_of_float, list_of_float_again);
        let distinct: HashSet<TypeId> = HashSet::from([
            list_of_float,
            list_of_bool,
            set_of_float,
            option_of_float,
            map_of_string_to_int,
            map_of_int_to_string,
        ]);
        assert_eq!(distinct.len(), 6);
        assert_eq!(
            registry.get_kind(map_of_string_to_int).as_deref(),
            Some(&TypeKind::Map(TypeId::STRING, TypeId::I32))
        );
    }

    #[test]
    fn test_intern_returns_the_existing_type_id() {
        let mut state: RegistryState = RegistryState::new();
        let first: TypeId = state.intern(TypeKind::List(TypeId::U8));
        let second: TypeId = state.intern(TypeKind::List(TypeId::U8));
        let other: TypeId = state.intern(TypeKind::Set(TypeId::U8));
        assert_eq!(first, second);
        assert_ne!(first, other);
    }

    #[test]
    fn test_concurrent_container_interning() {
        const THREAD_COUNT: usize = 8;
        let registry: Arc<TypeRegistry> = Arc::new(TypeRegistry::new());
        let handles: Vec<thread::JoinHandle<(TypeId, TypeId)>> = (0..THREAD_COUNT)
            .map(|_| {
                let registry: Arc<TypeRegistry> = Arc::clone(&registry);
                thread::spawn(move || {
                    (
                        registry.get_or_register_list(TypeId::F64),
                        registry.get_or_register_map(TypeId::STRING, TypeId::BOOL),
                    )
                })
            })
            .collect();
        let results: Vec<(TypeId, TypeId)> = handles.into_iter().map(|handle| handle.join().unwrap()).collect();

        assert_ne!(results[0].0, results[0].1);
        assert!(results.iter().all(|result| *result == results[0]));
    }
}
