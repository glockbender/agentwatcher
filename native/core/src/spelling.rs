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
    };
}

pub(crate) use {listed, spelled};
