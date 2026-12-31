use crate::error::{CheckError, CheckErrorKind};
use crate::lookup::TypeLookup;
use carbide_parser::{EnumDeclaration, NewTypeDeclaration, Spanned, StructDeclaration, TypeExpression};
use carbide_types::{
    EnumDef, EnumDefBuilder, EnumName, FieldName, NewTypeDef, Span, StructDef, StructDefBuilder, StructName, TypeError,
    TypeId, TypeName, TypeRegistry, VacantField, VacantVariant, VariantName, VariantRefusal,
};

/// Registers the types that a program defines, one at a time. A definition can only use types that are registered
/// already, so there are no forward references and no type contains itself.
pub(crate) struct TypeRegistrar<'registry> {
    registry: &'registry TypeRegistry,
}

impl<'registry> TypeRegistrar<'registry> {
    pub(crate) const fn new(registry: &'registry TypeRegistry) -> Self {
        Self { registry }
    }

    const fn lookup(&self) -> TypeLookup<'registry> {
        TypeLookup::new(self.registry)
    }

    /// Fails if there is a type with this name already, which is reported before anything wrong with the members.
    fn require_free_name(&self, type_name: &TypeName, span: Span) -> Result<(), CheckError> {
        Self::as_check_result(self.registry.require_free_name(type_name), span)
    }

    pub(crate) fn register_new_type(&self, declaration: &NewTypeDeclaration) -> Result<TypeId, CheckError> {
        self.require_free_name(&TypeName::from(declaration.name().item()), declaration.name().span())?;
        let wrapped_type_id: TypeId = self.lookup().resolve(declaration.wrapped_type())?;
        let definition: NewTypeDef = NewTypeDef::new(declaration.name().item().clone(), wrapped_type_id);
        Self::as_check_result(self.registry.register_new_type(definition), declaration.name().span())
    }

    /// The fields are checked one at a time, so that errors are reported in the order of the source.
    pub(crate) fn register_struct(&self, declaration: &StructDeclaration) -> Result<TypeId, CheckError> {
        let struct_name: StructName = declaration.name().item().clone();
        self.require_free_name(&TypeName::from(&struct_name), declaration.name().span())?;
        let mut builder: StructDefBuilder = StructDefBuilder::new(struct_name.clone());
        for field in declaration.fields() {
            let name: &Spanned<FieldName> = field.item().name();
            let Some(vacant_field): Option<VacantField<'_>> = builder.vacant_field(name.item().clone()) else {
                let kind: CheckErrorKind = CheckErrorKind::DuplicateField {
                    struct_name,
                    field_name: name.item().clone(),
                };
                return Err(kind.at(name.span()));
            };
            vacant_field.declare(self.lookup().resolve(field.item().declared_type())?);
        }
        let definition: StructDef = builder.finish();
        Self::as_check_result(self.registry.register_struct(definition), declaration.name().span())
    }

    /// The variants are checked one at a time, so that errors are reported in the order of the source.
    pub(crate) fn register_enum(&self, declaration: &EnumDeclaration) -> Result<TypeId, CheckError> {
        let enum_name: EnumName = declaration.name().item().clone();
        self.require_free_name(&TypeName::from(&enum_name), declaration.name().span())?;
        let mut builder: EnumDefBuilder = EnumDefBuilder::new(enum_name.clone());
        for variant in declaration.variants() {
            let name: &Spanned<VariantName> = variant.item().name();
            let vacant_variant: VacantVariant<'_> =
                builder
                    .vacant_variant(name.item().clone())
                    .map_err(|refusal: VariantRefusal| {
                        Self::variant_refusal(refusal, &enum_name, name.item()).at(name.span())
                    })?;
            let payload_type_ids: Vec<TypeId> = variant
                .item()
                .payload_types()
                .iter()
                .map(|payload_type: &TypeExpression| self.lookup().resolve(payload_type))
                .collect::<Result<_, CheckError>>()?;
            vacant_variant.declare(payload_type_ids);
        }
        // A lack of variants is reported at the name of the enum.
        let definition: EnumDef = builder
            .finish()
            .ok_or_else(|| CheckErrorKind::NoVariants(enum_name).at(declaration.name().span()))?;
        Self::as_check_result(self.registry.register_enum(definition), declaration.name().span())
    }

    /// Why `enum_name` cannot take the variant `variant_name`.
    fn variant_refusal(refusal: VariantRefusal, enum_name: &EnumName, variant_name: &VariantName) -> CheckErrorKind {
        match refusal {
            VariantRefusal::DuplicateName => CheckErrorKind::DuplicateVariant {
                enum_name: enum_name.clone(),
                variant_name: variant_name.clone(),
            },
            VariantRefusal::TooManyVariants => CheckErrorKind::TooManyVariants(enum_name.clone()),
        }
    }

    /// The registry's answer about a type name, with a refusal reported at `span`.
    fn as_check_result<Output>(result: Result<Output, TypeError>, span: Span) -> Result<Output, CheckError> {
        result.map_err(|error: TypeError| {
            let kind: CheckErrorKind = match error {
                TypeError::TypeNameAlreadyRegistered(type_name) => CheckErrorKind::DuplicateType(type_name),
                TypeError::BuiltinTypeName(type_constructor) => {
                    CheckErrorKind::BuiltinTypeRedefinition(type_constructor)
                }
            };
            kind.at(span)
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::checker::Checker;
    use crate::module::Module;
    use carbide_types::{
        EnumDef, EnumName, FieldDef, FieldName, NewTypeDef, NewTypeName, StructDef, StructName, TypeId, TypeKind,
        VariantDef, VariantName,
    };

    #[test]
    fn test_types_use_the_types_before_them() {
        let module: Module = Checker::accept(
            "(new-type Uuid String) (new-type UserId Uuid) (struct User (id UserId) (age Word8))
             (enum Found (Nobody) (Somebody User) (Both User User))",
        );
        let type_ids: &[TypeId] = module.defined_type_ids();
        let kinds: Vec<TypeKind> = type_ids
            .iter()
            .map(|&type_id: &TypeId| (*module.type_kind(type_id)).clone())
            .collect();
        let user_id: NewTypeDef = NewTypeDef::new(NewTypeName::new("UserId").unwrap(), type_ids[0]);
        assert_eq!(kinds[1], TypeKind::NewType(user_id));
        let field: fn(&str, TypeId) -> FieldDef =
            |name: &str, type_id: TypeId| FieldDef::new(FieldName::new(name).unwrap(), type_id);
        let user: StructDef = StructDef::new(
            StructName::new("User").unwrap(),
            vec![field("id", type_ids[1]), field("age", TypeId::U8)],
        )
        .unwrap();
        assert_eq!(kinds[2], TypeKind::Struct(user));
        let variant: fn(&str, &[TypeId]) -> VariantDef =
            |name: &str, payload: &[TypeId]| VariantDef::new(VariantName::new(name).unwrap(), payload.to_vec());
        let found: EnumDef = EnumDef::new(
            EnumName::new("Found").unwrap(),
            vec![
                variant("Nobody", &[]),
                variant("Somebody", &[type_ids[2]]),
                variant("Both", &[type_ids[2], type_ids[2]]),
            ],
        )
        .unwrap();
        assert_eq!(kinds[3], TypeKind::Enum(found));
    }

    #[test]
    fn test_taken_type_names_are_rejected() {
        assert_eq!(
            Checker::reject("(struct A) (new-type A Int32)"),
            "1:22: Type `A` is already defined"
        );
        assert_eq!(
            Checker::reject("(struct Int32)"),
            "1:9: Type `Int32` is already defined"
        );
        assert_eq!(
            Checker::reject("(enum Bool (A))"),
            "1:7: Type `Bool` is already defined"
        );
        // The name comes before the member that is wrong too.
        assert_eq!(
            Checker::reject("(struct A) (struct A (x Missing))"),
            "1:20: Type `A` is already defined"
        );
    }

    #[test]
    fn test_types_cannot_be_used_before_they_are_defined() {
        let cases: [(&str, &str); 6] = [
            (
                "(new-type A B) (struct B)",
                "1:13: Type `B` is not defined at this point",
            ),
            (
                "(struct Node (next Node))",
                "1:20: Type `Node` is not defined at this point",
            ),
            (
                "(enum Chain (Cons Int32 Chain))",
                "1:25: Type `Chain` is not defined at this point",
            ),
            (
                "(function f ((a A)) Int32 1i32)",
                "1:17: Type `A` is not defined at this point",
            ),
            ("(function f () A 1i32)", "1:16: Type `A` is not defined at this point"),
            (
                "(struct Node (children (List Node)))",
                "1:30: Type `Node` is not defined at this point",
            ),
        ];
        assert_eq!(
            Checker::reject("(function f () Int32 (let ((a (A))) 1i32)) (struct A)"),
            "1:32: Constructor `A` is not defined at this point"
        );
        for (source, message) in cases {
            assert_eq!(Checker::reject(source), message);
        }
    }

    #[test]
    fn test_types_that_a_type_constructor_makes_can_be_parts_of_types() {
        let module: Module = Checker::accept(
            "(struct Bag (words (List String)) (counts (Map String Word64)) (seen (Set Char)))
             (enum Maybe (Nested (Option (List (Option Int32)))))
             (new-type Names (List String))",
        );
        assert_eq!(module.defined_type_ids().len(), 3);
    }

    #[test]
    fn test_wrong_types_made_by_a_type_constructor_are_rejected() {
        for (source, message) in [
            (
                "(struct List)",
                "1:9: `List` is a built-in type and cannot be defined again",
            ),
            (
                "(enum Option (None))",
                "1:7: `Option` is a built-in type and cannot be defined again",
            ),
            (
                "(new-type Map Int32)",
                "1:11: `Map` is a built-in type and cannot be defined again",
            ),
            (
                "(new-type A (Int32 Char))",
                "1:13: Type `Int32` takes no type arguments",
            ),
            (
                "(new-type A (Pair Char))",
                "1:13: Type `Pair` is not defined at this point",
            ),
            (
                "(new-type A (Map Char))",
                "1:13: Wrong number of type arguments for `Map`: expected 2, found 1",
            ),
            (
                "(new-type A List)",
                "1:13: Wrong number of type arguments for `List`: expected 1, found 0",
            ),
            (
                "(new-type A (Option Char Char))",
                "1:13: Wrong number of type arguments for `Option`: expected 1, found 2",
            ),
        ] {
            assert_eq!(Checker::reject(source), message);
        }
    }

    #[test]
    fn test_an_enum_with_too_many_variants_is_rejected() {
        let variants: String = (0..=65_536).map(|number: u32| format!(" (V{number})")).collect();
        assert!(Checker::reject(&format!("(enum Big{variants})")).ends_with("Enum `Big` has more than 65536 variants"));
    }

    #[test]
    fn test_members_that_do_not_make_a_type_are_rejected() {
        assert_eq!(
            Checker::reject("(struct P (x Int32) (y Int32) (x Int32))"),
            "1:32: Struct `P` has the field `x` more than once"
        );
        assert_eq!(
            Checker::reject("(enum E (A) (B) (A) (A))"),
            "1:18: Enum `E` has the variant `A` more than once"
        );
        assert_eq!(Checker::reject("(enum Never)"), "1:7: Enum `Never` has no variants");
        // A repeated member comes before the unknown type that follows it, and after the one that precedes it.
        assert_eq!(
            Checker::reject("(struct P (x Int32) (x Int32) (y Missing))"),
            "1:22: Struct `P` has the field `x` more than once"
        );
        assert_eq!(
            Checker::reject("(enum E (A) (A) (B Missing))"),
            "1:14: Enum `E` has the variant `A` more than once"
        );
        assert_eq!(
            Checker::reject("(struct P (x Missing) (x Int32))"),
            "1:14: Type `Missing` is not defined at this point"
        );
        assert_eq!(
            Checker::reject("(enum E (A Missing) (A))"),
            "1:12: Type `Missing` is not defined at this point"
        );
    }
}
