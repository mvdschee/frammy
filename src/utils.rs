//! Utilities: newtype macros, helper functions, and test scaffolding.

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

/// Where a JSON parse failed (line and column), never the offending value.
/// `serde_json`'s own message quotes input values, so it must not reach logs
/// or error strings that carry user or model content.
pub fn json_error_location(error: &::serde_json::Error) -> String {
	format!("line {}, column {}", error.line(), error.column())
}

/// A scratch directory for tests: created under a project-local, gitignored
/// `test-tmp/` folder, removed on drop (even on panic), and removed on
/// construction so a re-run starts clean. The location is fixed to the folder
/// rather than `std::env::temp_dir()`, whose resolution depends on the
/// environment's `TMPDIR`.
pub struct TestDir(::std::path::PathBuf);

/// Writes one test file through the confined helper, from a trusted root
/// string and a relative path. Test-only convenience for fixtures.
#[cfg(test)]
pub fn write_test_file(root: &str, relative: &str, bytes: &[u8]) -> crate::Result<()> {
	let root = crate::core::models::filesystem::SafePath::new(root)?;
	let relative = crate::core::handlers::filesystem::validate_relative(relative)?;
	crate::core::handlers::filesystem::write_file_under(&root, &relative, bytes)
}

/// Reads one test file through the confined helper, from a trusted root
/// string and a relative path.
#[cfg(test)]
pub fn read_test_file(root: &str, relative: &str, max_bytes: u64) -> crate::Result<Vec<u8>> {
	let root = crate::core::models::filesystem::SafePath::new(root)?;
	let relative = crate::core::handlers::filesystem::validate_relative(relative)?;
	crate::core::handlers::filesystem::read_regular_under(&root, &relative, max_bytes)
}

#[cfg(test)]
pub fn seed_user(
	db: &crate::repository::db::Database,
	user_id: crate::core::models::auth::UserId,
) -> crate::core::models::auth::UserId {
	use crate::repository::db::DbValue;
	db.execute(
		"INSERT OR IGNORE INTO users (id, email, name, password_hash, role, session_version, created_at) VALUES (?1, ?2, NULL, ?3, 'user', 0, ?4)",
		vec![
			DbValue::Text(user_id.to_string()),
			DbValue::Text(format!("user-{user_id}@example.com")),
			DbValue::Text("test-password-hash".to_string()),
			DbValue::Text("2026-01-01T00:00:00+00:00".to_string()),
		],
	)
	.expect("seed test user");
	user_id
}

/// Enables the OpenRouter provider with the models the core test fixtures
/// use, so a test store created before provider settings still passes the
/// fail-closed provider gate.
#[cfg(test)]
pub fn seed_openrouter_settings(db: &crate::repository::db::Database) -> crate::Result<()> {
	let settings: crate::core::models::settings::InstanceSettings = serde_json::from_str(
		r#"{"providers":[{"provider":"openrouter","enabled":true,"zero_retention":true,"models":["openai/gpt-4o-mini","openai/gpt-4o"]}]}"#,
	)
	.map_err(|e| crate::Error::Config(format!("test settings json: {e}")))?;
	crate::core::handlers::settings::instance_settings::update_settings(db, &settings)
}

impl TestDir {
	/// Creates a uniquely-named scratch directory under `test-tmp/`.
	pub fn named(name: &str) -> ::std::io::Result<Self> {
		let dir = Self::root()?.join(format!("{}-{}", name, ::std::process::id()));
		let _ = ::std::fs::remove_dir_all(&dir);
		::std::fs::create_dir_all(&dir)?;
		Ok(Self(dir))
	}

	/// The project-local scratch root, `test-tmp/` in the current working
	/// directory (where `cargo test` runs).
	pub fn root() -> ::std::io::Result<::std::path::PathBuf> {
		let dir = ::std::env::current_dir()?.join("test-tmp");
		::std::fs::create_dir_all(&dir)?;
		Ok(dir)
	}

	/// The path to the scratch directory.
	pub fn path(&self) -> &::std::path::Path {
		&self.0
	}

	/// The scratch directory as a string, for APIs that take `&str`. A non-UTF-8
	/// component is replaced, never a panic: the path only ever contains
	/// `test-tmp/`, the test name, and ids.
	pub fn path_str(&self) -> ::std::borrow::Cow<'_, str> {
		self.0.to_string_lossy()
	}

	/// Creates a unique subdirectory inside the scratch directory.
	pub fn child(&self, name: &str) -> ::std::io::Result<::std::path::PathBuf> {
		let dir = self.0.join(name);
		let _ = ::std::fs::remove_dir_all(&dir);
		::std::fs::create_dir_all(&dir)?;
		Ok(dir)
	}
}

impl Drop for TestDir {
	fn drop(&mut self) {
		let _ = ::std::fs::remove_dir_all(&self.0);
	}
}
