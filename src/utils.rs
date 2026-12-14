//! Utilities: newtype macros and helper functions.

/// Distinct id type over [`Uuid`]. Unlike a type alias, the compiler rejects
/// an id used where a different id kind is expected (a user id passed as an
/// attachment id, say): every cross-kind use needs an explicit `From`/`parse`.
/// Derefs to `Uuid` and serializes as its string, so existing call sites keep
/// working.
#[macro_export]
macro_rules! id_newtype {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, ::serde::Serialize, ::serde::Deserialize)]
        pub struct $name(::uuid::Uuid);

        impl $name {
            /// A fresh random id.
            pub fn new() -> Self {
                Self(::uuid::Uuid::new_v4())
            }

            /// Parses the canonical string form; rejects anything else.
            pub fn parse(s: &str) -> std::result::Result<Self, ::uuid::Error> {
                Ok(Self(::uuid::Uuid::parse_str(s)?))
            }
        }

        impl From<::uuid::Uuid> for $name {
            fn from(v: ::uuid::Uuid) -> Self {
                Self(v)
            }
        }

        impl ::std::ops::Deref for $name {
            type Target = ::uuid::Uuid;
            fn deref(&self) -> &::uuid::Uuid {
                &self.0
            }
        }

        impl ::std::fmt::Display for $name {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                write!(f, "{}", self.0)
            }
        }
    };
}

#[macro_export]
macro_rules! newtype {
    ($(#[$meta:meta])* $name:ident($inner:ty) $(, derive($($extra:path),+ $(,)?))?) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq $(, $($extra),+)?)]
        pub struct $name($inner);

        impl ::std::ops::Deref for $name {
            type Target = $inner;
            fn deref(&self) -> &$inner {
                &self.0
            }
        }

        impl ::std::fmt::Display for $name {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                write!(f, "{}", self.0)
            }
        }
    };
}

/// Opaque string newtype for secrets. Like [`newtype!`] but deliberately
/// without the unsafe derives: no Debug and no Display, so the value can
/// never leak through formatting into logs or error messages. Derives
/// Clone/Serialize/Deserialize and generates `new` + `Deref<str>`.
#[macro_export]
macro_rules! safe_newtype {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, ::serde::Serialize, ::serde::Deserialize)]
        pub struct $name(String);

        impl $name {
            pub fn new(value: String) -> Self {
                Self(value)
            }

            /// Gives back the underlying `&str`. The name is the warning: the
            /// type is deliberately un-loggable (`Debug`/`Display` are not
            /// implemented), so the plaintext can only leave through this
            /// explicitly named method — `grep expose` finds every place a
            /// secret escapes in the clear.
            pub fn expose(&self) -> &str {
                &self.0
            }
        }

        impl ::std::ops::Deref for $name {
            type Target = str;
            fn deref(&self) -> &str {
                &self.0
            }
        }
    };
}
