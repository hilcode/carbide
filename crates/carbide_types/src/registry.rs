use crate::collection::TypeConstructor;
use crate::error::TypeError;
use crate::kind::{EnumDef, NewTypeDef, PrimitiveType, StructDef, TypeKind};
use crate::name::TypeName;
use crate::type_id::{TypeId, TypeTable};
use std::collections::HashMap;
use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};

/// Every table of the registry. They are kept consistent with each other, so they are only ever
/// changed together, by a method that runs under the registry's single write lock.
struct RegistryState {
    types: TypeTable,
    named_types: HashMap<TypeName, TypeId>,
    /// The types that the built-in type constructors have made so far, so that each is made only once.
    interned_types: HashMap<TypeKind, TypeId>,
}

impl RegistryState {
    #[must_use]
    fn new() -> Self {
        let mut state: Self = Self {
            types: TypeTable::default(),
            named_types: HashMap::new(),
            interned_types: HashMap::new(),
        };
        // In the order of `ALL`, which gives each primitive type the `TypeId` of its constant.
        for primitive_type in PrimitiveType::ALL {
            let type_name: TypeName = TypeName::new(primitive_type.name()).expect("primitive type names are valid");
            state
                .insert_named_type(type_name, TypeKind::Primitive(primitive_type))
                .expect("primitive type names are distinct");
        }
        state
    }

    fn require_free_name(&self, type_name: &TypeName) -> Result<(), TypeError> {
        if let Some(type_constructor) = TypeConstructor::from_name(type_name) {
            return Err(TypeError::BuiltinTypeName(type_constructor));
        }
        if self.named_types.contains_key(type_name) {
            return Err(TypeError::TypeNameAlreadyRegistered(type_name.clone()));
        }
        Ok(())
    }

    /// Registers a named type. Fails, leaving the registry unchanged, if the name is taken.
    ///
    /// A type can only refer to types that already exist, because only the registry creates
    /// `TypeId`s. A type can therefore never contain itself.
    fn insert_named_type(&mut self, type_name: TypeName, type_kind: TypeKind) -> Result<TypeId, TypeError> {
        self.require_free_name(&type_name)?;
        let assigned_type_id: TypeId = self.types.push(type_kind);
        self.named_types.insert(type_name, assigned_type_id);
        Ok(assigned_type_id)
    }

    /// The `TypeId` of `type_kind`, which a type constructor makes. It is assigned here unless it has one already.
    fn intern(&mut self, type_kind: TypeKind) -> TypeId {
        if let Some(&existing_type_id) = self.interned_types.get(&type_kind) {
            return existing_type_id;
        }
        let assigned_type_id: TypeId = self.types.push(type_kind.clone());
        self.interned_types.insert(type_kind, assigned_type_id);
        assigned_type_id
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

    /// # Errors
    ///
    /// If a type with the name of the struct is already registered.
    pub fn register_struct(&self, struct_definition: StructDef) -> Result<TypeId, TypeError> {
        let struct_name: TypeName = TypeName::from(struct_definition.name());
        self.write()
            .insert_named_type(struct_name, TypeKind::Struct(struct_definition))
    }

    /// # Errors
    ///
    /// If a type with the name of the new-type is already registered.
    pub fn register_new_type(&self, new_type_definition: NewTypeDef) -> Result<TypeId, TypeError> {
        let new_type_name: TypeName = TypeName::from(new_type_definition.name());
        self.write()
            .insert_named_type(new_type_name, TypeKind::NewType(new_type_definition))
    }

    /// # Errors
    ///
    /// If a type with the name of the enum is already registered.
    pub fn register_enum(&self, enum_definition: EnumDef) -> Result<TypeId, TypeError> {
        let enum_name: TypeName = TypeName::from(enum_definition.name());
        self.write()
            .insert_named_type(enum_name, TypeKind::Enum(enum_definition))
    }

    /// The type `(List element)`.
    pub fn list_of(&self, element_type_id: TypeId) -> TypeId {
        self.get_or_register(TypeKind::List(element_type_id))
    }

    /// The type `(Map key value)`.
    pub fn map_of(&self, key_type_id: TypeId, value_type_id: TypeId) -> TypeId {
        self.get_or_register(TypeKind::Map(key_type_id, value_type_id))
    }

    /// The type `(Set element)`.
    pub fn set_of(&self, element_type_id: TypeId) -> TypeId {
        self.get_or_register(TypeKind::Set(element_type_id))
    }

    /// The type `(Option element)`.
    pub fn option_of(&self, element_type_id: TypeId) -> TypeId {
        self.get_or_register(TypeKind::Option(element_type_id))
    }

    /// Most types that are asked for exist already, which the read lock is enough to find. Another thread may register
    /// the type before the write lock is taken, so `intern` looks again.
    fn get_or_register(&self, type_kind: TypeKind) -> TypeId {
        // A statement of its own, so that the read lock is released before the write lock is taken.
        let existing: Option<TypeId> = self.read().interned_types.get(&type_kind).copied();
        existing.unwrap_or_else(|| self.write().intern(type_kind))
    }

    /// Tells whether a type could be registered under `name`, before there is a definition to register.
    ///
    /// # Errors
    ///
    /// If a type with this name is already registered.
    pub fn require_free_name(&self, name: &TypeName) -> Result<(), TypeError> {
        self.read().require_free_name(name)
    }

    #[must_use]
    pub fn find_type_id(&self, name: &TypeName) -> Option<TypeId> {
        self.read().named_types.get(name).copied()
    }

    #[must_use]
    pub fn get_kind(&self, type_id: TypeId) -> Arc<TypeKind> {
        Arc::clone(&self.read().types[type_id])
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
    use std::sync::Arc;
    use std::sync::Barrier;
    use std::thread::scope;
    use std::thread::spawn;
    use std::thread::JoinHandle;

    #[test]
    fn test_a_name_is_free_until_it_is_registered() {
        let registry: TypeRegistry = TypeRegistry::new();
        let name: TypeName = TypeName::new("Uuid").unwrap();
        assert_eq!(registry.require_free_name(&name), Ok(()));
        registry
            .register_new_type(NewTypeDef::new(NewTypeName::new("Uuid").unwrap(), TypeId::STRING))
            .unwrap();
        assert_eq!(
            registry.require_free_name(&name),
            Err(TypeError::TypeNameAlreadyRegistered(name))
        );
    }

    #[test]
    fn test_primitive_initialization() {
        let registry: TypeRegistry = TypeRegistry::new();
        assert_eq!(
            registry.find_type_id(&TypeName::new("Bool").unwrap()),
            Some(TypeId::BOOL)
        );
        assert_eq!(
            registry.find_type_id(&TypeName::new("Float64").unwrap()),
            Some(TypeId::F64)
        );
        assert_eq!(
            registry.find_type_id(&TypeName::new("String").unwrap()),
            Some(TypeId::STRING)
        );
        for primitive_type in PrimitiveType::ALL {
            assert_eq!(
                *registry.get_kind(primitive_type.type_id()),
                TypeKind::Primitive(primitive_type)
            );
        }
    }

    #[test]
    fn test_register_struct_cardinality() {
        let registry: TypeRegistry = TypeRegistry::new();

        let empty_struct: StructDef = StructDef::new(StructName::new("EmptyUnit").unwrap(), Vec::new()).unwrap();
        let empty_id: TypeId = registry.register_struct(empty_struct).unwrap();
        assert!(matches!(*registry.get_kind(empty_id), TypeKind::Struct(_)));

        let single_field_struct: StructDef = StructDef::new(
            StructName::new("Label").unwrap(),
            vec![FieldDef::new(FieldName::new("text").unwrap(), TypeId::STRING)],
        )
        .unwrap();
        let single_field_id: TypeId = registry.register_struct(single_field_struct).unwrap();
        assert_ne!(single_field_id, empty_id);

        let point_struct: StructDef = StructDef::new(
            StructName::new("Point3D").unwrap(),
            vec![
                FieldDef::new(FieldName::new("x").unwrap(), TypeId::F64),
                FieldDef::new(FieldName::new("y").unwrap(), TypeId::F64),
                FieldDef::new(FieldName::new("z").unwrap(), TypeId::F64),
            ],
        )
        .unwrap();
        let point_id: TypeId = registry.register_struct(point_struct).unwrap();
        assert_ne!(point_id, single_field_id);
    }

    #[test]
    fn test_register_nested_new_types() {
        let registry: TypeRegistry = TypeRegistry::new();

        let uuid_id: TypeId = registry
            .register_new_type(NewTypeDef::new(NewTypeName::new("Uuid").unwrap(), TypeId::STRING))
            .unwrap();
        let user_id: TypeId = registry
            .register_new_type(NewTypeDef::new(NewTypeName::new("UserId").unwrap(), uuid_id))
            .unwrap();

        assert_ne!(uuid_id, TypeId::STRING);
        assert_ne!(uuid_id, user_id);
        assert_eq!(registry.find_type_id(&TypeName::new("UserId").unwrap()), Some(user_id));
        assert_eq!(
            *registry.get_kind(user_id),
            TypeKind::NewType(NewTypeDef::new(NewTypeName::new("UserId").unwrap(), uuid_id))
        );
    }

    #[test]
    fn test_primitive_name_cannot_be_reused() {
        let registry: TypeRegistry = TypeRegistry::new();

        let duplicate: TypeError = registry
            .register_new_type(NewTypeDef::new(NewTypeName::new("Bool").unwrap(), TypeId::STRING))
            .unwrap_err();
        assert_eq!(
            duplicate,
            TypeError::TypeNameAlreadyRegistered(TypeName::new("Bool").unwrap())
        );
    }

    #[test]
    fn test_duplicate_type_name_error() {
        let registry: TypeRegistry = TypeRegistry::new();
        let first_struct: StructDef = StructDef::new(
            StructName::new("Point").unwrap(),
            vec![FieldDef::new(FieldName::new("x").unwrap(), TypeId::F64)],
        )
        .unwrap();
        let duplicate_struct: StructDef = StructDef::new(
            StructName::new("Point").unwrap(),
            vec![FieldDef::new(FieldName::new("y").unwrap(), TypeId::F64)],
        )
        .unwrap();

        assert!(registry.register_struct(first_struct).is_ok());
        let error: TypeError = registry.register_struct(duplicate_struct).unwrap_err();
        assert_eq!(
            error,
            TypeError::TypeNameAlreadyRegistered(TypeName::new("Point").unwrap())
        );
    }

    #[test]
    fn test_duplicate_enum_name_error() {
        let registry: TypeRegistry = TypeRegistry::new();
        let variants: Vec<VariantDef> = vec![VariantDef::new(VariantName::new("Active").unwrap(), Vec::new())];
        let first_enum: EnumDef = EnumDef::new(EnumName::new("Status").unwrap(), variants.clone()).unwrap();
        let duplicate_enum: EnumDef = EnumDef::new(EnumName::new("Status").unwrap(), variants).unwrap();

        assert!(registry.register_enum(first_enum).is_ok());
        let error: TypeError = registry.register_enum(duplicate_enum).unwrap_err();
        assert_eq!(
            error,
            TypeError::TypeNameAlreadyRegistered(TypeName::new("Status").unwrap())
        );
    }

    #[test]
    fn test_register_enum_cardinality() {
        let registry: TypeRegistry = TypeRegistry::new();

        let enum_definition: EnumDef = EnumDef::new(
            EnumName::new("Shape").unwrap(),
            vec![
                VariantDef::new(VariantName::new("Point").unwrap(), Vec::new()),
                VariantDef::new(VariantName::new("Circle").unwrap(), vec![TypeId::F64]),
                VariantDef::new(VariantName::new("Rectangle").unwrap(), vec![TypeId::F64, TypeId::F64]),
            ],
        )
        .unwrap();

        let enum_id: TypeId = registry.register_enum(enum_definition.clone()).unwrap();
        let kind: Arc<TypeKind> = registry.get_kind(enum_id);
        assert_eq!(*kind, TypeKind::Enum(enum_definition));
    }

    #[test]
    fn test_concurrent_registration_of_one_name_succeeds_once() {
        const THREAD_COUNT: usize = 8;
        let registry: Arc<TypeRegistry> = Arc::new(TypeRegistry::new());
        let start: Arc<Barrier> = Arc::new(Barrier::new(THREAD_COUNT));
        let handles: Vec<JoinHandle<Result<TypeId, TypeError>>> = (0..THREAD_COUNT)
            .map(|_| {
                let registry: Arc<TypeRegistry> = Arc::clone(&registry);
                let start: Arc<Barrier> = Arc::clone(&start);
                spawn(move || {
                    start.wait();
                    registry.register_new_type(NewTypeDef::new(NewTypeName::new("Shared").unwrap(), TypeId::STRING))
                })
            })
            .collect();
        let results: Vec<Result<TypeId, TypeError>> =
            handles.into_iter().map(|handle| handle.join().unwrap()).collect();
        let successes: Vec<&TypeId> = results.iter().filter_map(|result| result.as_ref().ok()).collect();
        assert_eq!(successes.len(), 1);
        assert_eq!(
            registry.find_type_id(&TypeName::new("Shared").unwrap()),
            Some(*successes[0])
        );
        let taken: TypeError = TypeError::TypeNameAlreadyRegistered(TypeName::new("Shared").unwrap());
        let failures: Vec<&TypeError> = results.iter().filter_map(|result| result.as_ref().err()).collect();
        assert_eq!(failures, vec![&taken; THREAD_COUNT - 1]);
    }

    #[test]
    fn test_type_registry_default() {
        let registry: TypeRegistry = TypeRegistry::default();
        assert_eq!(
            *registry.get_kind(TypeId::BOOL),
            TypeKind::Primitive(PrimitiveType::Bool)
        );
    }

    #[test]
    fn test_each_built_in_type_is_made_once() {
        let registry: TypeRegistry = TypeRegistry::new();
        let list: TypeId = registry.list_of(TypeId::I32);
        let set: TypeId = registry.set_of(TypeId::I32);
        let option: TypeId = registry.option_of(TypeId::I32);
        let map: TypeId = registry.map_of(TypeId::I32, TypeId::BOOL);
        assert_eq!(registry.list_of(TypeId::I32), list);
        assert_eq!(registry.set_of(TypeId::I32), set);
        assert_eq!(registry.option_of(TypeId::I32), option);
        assert_eq!(registry.map_of(TypeId::I32, TypeId::BOOL), map);
        assert_ne!(registry.map_of(TypeId::BOOL, TypeId::I32), map);
        assert_ne!(list, set);
        assert_ne!(set, option);
        assert_eq!(*registry.get_kind(map), TypeKind::Map(TypeId::I32, TypeId::BOOL));
    }

    #[test]
    fn test_interning_checks_again_under_the_write_lock() {
        let registry: TypeRegistry = TypeRegistry::new();
        let first: TypeId = registry.write().intern(TypeKind::List(TypeId::I32));
        assert_eq!(registry.write().intern(TypeKind::List(TypeId::I32)), first);
    }

    #[test]
    fn test_concurrent_interning_of_one_type_yields_one_type_id() {
        const THREAD_COUNT: usize = 16;
        let registry: TypeRegistry = TypeRegistry::new();
        let barrier: Barrier = Barrier::new(THREAD_COUNT);
        let type_ids: Vec<TypeId> = scope(|scope| {
            let threads: Vec<_> = (0..THREAD_COUNT)
                .map(|_| {
                    scope.spawn(|| {
                        barrier.wait();
                        registry.list_of(TypeId::F64)
                    })
                })
                .collect();
            threads.into_iter().map(|thread| thread.join().unwrap()).collect()
        });
        assert!(type_ids.iter().all(|&type_id: &TypeId| type_id == type_ids[0]));
    }

    #[test]
    fn test_the_names_of_type_constructors_cannot_be_registered() {
        let registry: TypeRegistry = TypeRegistry::new();
        for type_constructor in TypeConstructor::all() {
            let name: TypeName = TypeName::new(type_constructor.to_string()).unwrap();
            assert_eq!(
                registry.require_free_name(&name),
                Err(TypeError::BuiltinTypeName(type_constructor))
            );
        }
    }
}
