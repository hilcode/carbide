use crate::value::Value;
use std::fmt::{Display, Formatter, Result as FmtResult};

/// Which variant of `Value` a value is, without its contents. A host function's signature is stated in these, because
/// they are all that the VM can tell about a value at run time: integers of every width up to 64 bits share one kind
/// per signedness, and new-types have the kind of the type that they wrap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueKind {
    Unit,
    Bool,
    Int,
    UInt,
    Int128,
    UInt128,
    Float,
    Char,
    String,
    Struct,
    Enum,
    List,
    Map,
    Set,
}

impl ValueKind {
    #[must_use]
    pub fn of(value: &Value) -> Self {
        match value {
            Value::Unit => Self::Unit,
            Value::Bool(_) => Self::Bool,
            Value::Int(_) => Self::Int,
            Value::UInt(_) => Self::UInt,
            Value::Int128(_) => Self::Int128,
            Value::UInt128(_) => Self::UInt128,
            Value::Float(_) => Self::Float,
            Value::Char(_) => Self::Char,
            Value::String(_) => Self::String,
            Value::Struct(_) => Self::Struct,
            Value::Enum { .. } => Self::Enum,
            Value::List(_) => Self::List,
            Value::Map(_) => Self::Map,
            Value::Set(_) => Self::Set,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unit => "unit",
            Self::Bool => "bool",
            Self::Int => "int",
            Self::UInt => "uint",
            Self::Int128 => "int128",
            Self::UInt128 => "uint128",
            Self::Float => "float",
            Self::Char => "char",
            Self::String => "string",
            Self::Struct => "struct",
            Self::Enum => "enum",
            Self::List => "list",
            Self::Map => "map",
            Self::Set => "set",
        }
    }
}

impl Display for ValueKind {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        formatter.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::ValueKind;
    use crate::ordered_value::OrderedValue;
    use crate::value::Value;
    use imbl::{OrdMap, OrdSet, Vector};
    use smol_str::SmolStr;
    use std::sync::Arc;

    #[test]
    fn test_every_value_has_its_kind() {
        let cases: Vec<(Value, ValueKind, &str)> = vec![
            (Value::Unit, ValueKind::Unit, "unit"),
            (Value::Bool(true), ValueKind::Bool, "bool"),
            (Value::Int(1), ValueKind::Int, "int"),
            (Value::UInt(1), ValueKind::UInt, "uint"),
            (Value::Int128(1), ValueKind::Int128, "int128"),
            (Value::UInt128(1), ValueKind::UInt128, "uint128"),
            (Value::Float(1.0), ValueKind::Float, "float"),
            (Value::Char('a'), ValueKind::Char, "char"),
            (Value::String(SmolStr::new("a")), ValueKind::String, "string"),
            (Value::Struct(Arc::new([])), ValueKind::Struct, "struct"),
            (Value::none(), ValueKind::Enum, "enum"),
            (Value::List(Vector::new()), ValueKind::List, "list"),
            (Value::Map(OrdMap::<OrderedValue, Value>::new()), ValueKind::Map, "map"),
            (Value::Set(OrdSet::<OrderedValue>::new()), ValueKind::Set, "set"),
        ];
        for (value, kind, name) in cases {
            assert_eq!(ValueKind::of(&value), kind);
            assert_eq!(kind.to_string(), name);
        }
    }
}
