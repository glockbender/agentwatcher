//! Enums declared together with the list of their values.
//!
//! A list of an enum's values kept beside it by hand is checked by nobody: a value added to
//! the enum and not to the list still compiles, and whatever reads the list — a name looked
//! up, a table walked in a test — passes it over without a word. Declared through these
//! macros the list is written by the declaration itself.

/// An enum and `ALL`, every value of it in the order declared.
macro_rules! listed {
    (
        $(#[$meta:meta])*
        $visibility:vis enum $name:ident {
            $($(#[$value_meta:meta])* $value:ident,)+
        }
    ) => {
        $(#[$meta])*
        $visibility enum $name {
            $($(#[$value_meta])* $value,)+
        }

        impl $name {
            /// Every value, in the order declared.
            pub const ALL: [Self; [$($name::$value),+].len()] = [$($name::$value),+];
        }
    };
}

/// An enum whose every value has one spelling: `ALL`, `name` and `named`.
macro_rules! spelled {
    (
        $(#[$meta:meta])*
        $visibility:vis enum $name:ident {
            $($(#[$value_meta:meta])* $value:ident = $spelling:literal,)+
        }
    ) => {
        $crate::spelling::listed! {
            $(#[$meta])*
            $visibility enum $name {
                $($(#[$value_meta])* $value,)+
            }
        }

        impl $name {
            /// This value as it is spelled.
            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$value => $spelling,)+
                }
            }

            /// The value a spelling names, when there is one.
            pub fn named(name: &str) -> Option<Self> {
                Self::ALL.into_iter().find(|value| value.name() == name)
            }
        }

        impl From<$crate::spelling::Swift<$name>> for $name {
            fn from(value: $crate::spelling::Swift<$name>) -> Self {
                value.0
            }
        }

        impl $crate::spelling::Spelled for $name {
            fn name(self) -> &'static str {
                $name::name(self)
            }

            fn named(name: &str) -> Option<Self> {
                $name::named(name)
            }
        }
    };
}

/// What `spelled!` gives an enum, for code that writes or reads any of them: a file's fields
/// and the bridge's wire are spelled through it rather than by a list of their own.
pub(crate) trait Spelled: Copy + Sized {
    /// This value as it is spelled.
    fn name(self) -> &'static str;
    /// The value a spelling names, when there is one.
    fn named(name: &str) -> Option<Self>;
}

/// A value of a `spelled!` enumeration, written and read by its spelling — the words its Swift
/// type's cases are named with. A word no value has refuses the file, as an unknown case does
/// Swift's decoder.
#[derive(Clone, Copy)]
pub(crate) struct Swift<T>(pub(crate) T);

impl<T: Spelled> serde::Serialize for Swift<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.0.name())
    }
}

impl<'de, T: Spelled> serde::Deserialize<'de> for Swift<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let word = <std::borrow::Cow<'de, str> as serde::Deserialize>::deserialize(deserializer)?;
        T::named(&word)
            .map(Self)
            .ok_or_else(|| serde::de::Error::custom(format!("no case is spelled `{word}`")))
    }
}

pub(crate) use {listed, spelled};
