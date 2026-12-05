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
        }

        impl ::std::ops::Deref for $name {
            type Target = str;
            fn deref(&self) -> &str {
                &self.0
            }
        }
    };
}
