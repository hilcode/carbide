pub use smol_str::SmolStr;

/// Defines a distinct name type, so that names of different kinds of things cannot be mixed up.
#[macro_export]
macro_rules! define_name {
    ($name:ident) => {
        #[derive(Debug, Clone, PartialEq, Eq, Hash)]
        pub struct $name($crate::SmolStr);

        impl $name {
            pub fn new(name: impl Into<$crate::SmolStr>) -> Self {
                Self(name.into())
            }
        }

        // Available to the tests of every crate that enables the `test-support` feature, not only to the tests
        // of the crate that expands this macro, because `cfg(test)` is off in a dependency.
        #[cfg(any(test, feature = "test-support"))]
        impl $name {
            #[must_use]
            pub fn as_str(&self) -> &str {
                self.0.as_str()
            }
        }

        impl PartialEq<str> for $name {
            fn eq(&self, other: &str) -> bool {
                self.0 == other
            }
        }

        impl From<&str> for $name {
            fn from(name: &str) -> Self {
                Self::new(name)
            }
        }

        impl From<$crate::SmolStr> for $name {
            fn from(name: $crate::SmolStr) -> Self {
                Self(name)
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(formatter, "{}", self.0)
            }
        }
    };
}

// The name of a type of any kind. Every type name is unique in a `TypeRegistry`, whatever kind of type it names.
define_name!(TypeName);
define_name!(StructName);
define_name!(EnumName);
define_name!(NewTypeName);
define_name!(VariantName);
define_name!(FieldName);

macro_rules! convert_to_type_name {
    ($($kind_name:ident),+) => {
        $(
            impl From<&$kind_name> for TypeName {
                fn from(kind_name: &$kind_name) -> Self {
                    Self(kind_name.0.clone())
                }
            }
        )+
    };
}

convert_to_type_name!(StructName, EnumName, NewTypeName);

#[cfg(test)]
mod tests {
    use super::*;

    define_name!(ExampleName);

    #[test]
    fn test_defined_name_conversions_and_display() {
        let name: ExampleName = ExampleName::from("Point2D");
        let from_smol: ExampleName = ExampleName::from(SmolStr::new("Point2D"));
        assert_eq!(name, from_smol);
        assert_ne!(name, ExampleName::from("Point3D"));
        assert_eq!(name.as_str(), "Point2D");
        assert!(name == *"Point2D");
        assert!(name != *"Point3D");
        assert_eq!(format!("{name}"), "Point2D");
    }

    #[test]
    fn test_kind_names_convert_to_type_names() {
        assert_eq!(TypeName::from(&StructName::new("Point")), TypeName::new("Point"));
        assert_eq!(TypeName::from(&EnumName::new("Shape")), TypeName::new("Shape"));
        assert_eq!(TypeName::from(&NewTypeName::new("Uuid")), TypeName::new("Uuid"));
    }
}
