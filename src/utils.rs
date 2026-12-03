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
