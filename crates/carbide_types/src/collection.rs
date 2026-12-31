//! The collection and option types that are built in, and the names that come with them.

use crate::arity::Arity;
use crate::kind::VariantIndex;
use std::fmt::{Display, Formatter, Result as FmtResult};

/// Defines an enum of built-in names, with the list of all of its variants and the name of each, so that none can be
/// left out.
macro_rules! define_named {
    ($(#[$documentation:meta])* $type_name:ident { $($variant:ident => $name:literal;)+ }) => {
        $(#[$documentation])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum $type_name {
            $($variant),+
        }

        impl $type_name {
            const ALL: [Self; [$(Self::$variant),+].len()] = [$(Self::$variant),+];

            /// Every value, in declaration order.
            pub fn all() -> impl Iterator<Item = Self> {
                Self::ALL.into_iter()
            }

            /// The name that source code uses for this.
            const fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name),+
                }
            }

            /// The one that source text calls `name`, if there is one.
            #[must_use]
            pub fn from_name<Name: PartialEq<str> + ?Sized>(name: &Name) -> Option<Self> {
                Self::ALL.into_iter().find(|candidate: &Self| *name == *candidate.name())
            }
        }

        impl Display for $type_name {
            fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
                formatter.write_str(self.name())
            }
        }
    };
}

define_named! {
    /// The type constructors that are built in. Applied to types, each makes a type.
    TypeConstructor {
        List => "List";
        Map => "Map";
        Set => "Set";
        Option => "Option";
    }
}

impl TypeConstructor {
    /// How many types the constructor is applied to.
    #[must_use]
    pub const fn arity(self) -> Arity {
        match self {
            Self::List | Self::Set | Self::Option => Arity::ONE,
            Self::Map => Arity::TWO,
        }
    }

    /// Whether built-in functions are qualified by this type, as `List::size` is.
    #[must_use]
    pub const fn has_functions(self) -> bool {
        match self {
            Self::List | Self::Map | Self::Set => true,
            Self::Option => false,
        }
    }
}

define_named! {
    /// The built-in functions on collections that are called with a fixed number of arguments. Each works on one kind
    /// of collection, whose name qualifies it.
    CollectionFunction {
        ListSize => "List::size";
        ListGet => "List::get";
        ListFirst => "List::first";
        ListLast => "List::last";
        ListAppend => "List::append";
        ListPrepend => "List::prepend";
        ListConcat => "List::concat";
        MapSize => "Map::size";
        MapGet => "Map::get";
        MapInsert => "Map::insert";
        MapRemove => "Map::remove";
        MapContains => "Map::contains";
        SetSize => "Set::size";
        SetInsert => "Set::insert";
        SetRemove => "Set::remove";
        SetContains => "Set::contains";
    }
}

impl CollectionFunction {
    /// How many arguments the function takes.
    #[must_use]
    pub const fn arity(self) -> Arity {
        match self {
            Self::ListSize | Self::ListFirst | Self::ListLast | Self::MapSize | Self::SetSize => Arity::ONE,
            Self::ListGet
            | Self::ListAppend
            | Self::ListPrepend
            | Self::ListConcat
            | Self::MapGet
            | Self::MapRemove
            | Self::MapContains
            | Self::SetInsert
            | Self::SetRemove
            | Self::SetContains => Arity::TWO,
            Self::MapInsert => Arity::THREE,
        }
    }
}

define_named! {
    /// The built-in names whose forms are not calls with a fixed number of arguments: `list` takes any number of
    /// elements, `empty` takes a type, and `map` and the `fold`s take the name of a function.
    SpecialForm {
        List => "list";
        Empty => "empty";
        ListMap => "List::map";
        ListFold => "List::fold";
        SetFold => "Set::fold";
        MapFold => "Map::fold";
    }
}

/// Which kind of collection a `fold` goes through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FoldKind {
    List,
    Set,
    Map,
}

impl FoldKind {
    /// The form that source text writes for this.
    #[must_use]
    pub const fn form(self) -> SpecialForm {
        match self {
            Self::List => SpecialForm::ListFold,
            Self::Set => SpecialForm::SetFold,
            Self::Map => SpecialForm::MapFold,
        }
    }
}

define_named! {
    /// The variants of the built-in `Option` enum, in declaration order.
    OptionVariant {
        None => "None";
        Some => "Some";
    }
}

impl OptionVariant {
    /// Which variant of `Option` this is.
    #[must_use]
    pub const fn index(self) -> VariantIndex {
        match self {
            Self::None => VariantIndex::NONE,
            Self::Some => VariantIndex::SOME,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CollectionFunction, OptionVariant, SpecialForm, TypeConstructor};
    use crate::arity::Arity;
    use crate::kind::VariantIndex;
    use crate::name::TypeName;

    #[test]
    fn test_every_name_finds_its_value() {
        for constructor in TypeConstructor::all() {
            let name: TypeName = TypeName::new(constructor.to_string()).unwrap();
            assert_eq!(TypeConstructor::from_name(&name), Some(constructor));
        }
        for function in CollectionFunction::all() {
            assert_eq!(CollectionFunction::from_name(&function.to_string()), Some(function));
        }
        for form in SpecialForm::all() {
            assert_eq!(SpecialForm::from_name(&form.to_string()), Some(form));
        }
        for variant in OptionVariant::all() {
            assert_eq!(OptionVariant::from_name(&variant.to_string()), Some(variant));
        }
    }

    #[test]
    fn test_other_names_find_nothing() {
        assert_eq!(TypeConstructor::from_name(&TypeName::new("Vector").unwrap()), None);
        assert_eq!(CollectionFunction::from_name("size"), None);
        assert_eq!(SpecialForm::from_name("map"), None);
        assert_eq!(OptionVariant::from_name("Maybe"), None);
    }

    #[test]
    fn test_type_constructor_arities() {
        for constructor in TypeConstructor::all() {
            let expected: Arity = if constructor == TypeConstructor::Map {
                Arity::TWO
            } else {
                Arity::ONE
            };
            assert_eq!(constructor.arity(), expected);
        }
    }

    #[test]
    fn test_exactly_the_types_that_qualify_a_function_have_functions() {
        for constructor in TypeConstructor::all() {
            let prefix: String = format!("{constructor}::");
            let qualifies: bool = CollectionFunction::all().any(|function| function.to_string().starts_with(&prefix));
            assert_eq!(constructor.has_functions(), qualifies, "{constructor}");
        }
    }

    #[test]
    fn test_collection_function_arities() {
        assert_eq!(CollectionFunction::ListSize.arity(), Arity::ONE);
        assert_eq!(CollectionFunction::SetInsert.arity(), Arity::TWO);
        assert_eq!(CollectionFunction::MapInsert.arity(), Arity::THREE);
    }

    #[test]
    fn test_option_variants_are_numbered_in_declaration_order() {
        assert_eq!(OptionVariant::None.index(), VariantIndex::NONE);
        assert_eq!(OptionVariant::Some.index(), VariantIndex::SOME);
        assert_ne!(VariantIndex::NONE, VariantIndex::SOME);
    }
}
