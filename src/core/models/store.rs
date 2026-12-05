use crate::{
	Error, Result,
	core::{
		handlers::filesystem::{read_file, write_file},
		models::{
			auth::{Email, RefreshTokenRecord, User},
			filesystem::SafePath,
		},
	},
};
use serde::{Deserialize, Serialize};

/// Whitelist: invited emails, stored in the central store file.
/// An entry is "consumed" by removing it once the account is created.
pub type Whitelist = Vec<Email>;

/// Central store: everything that must survive a restart, in one JSON file
/// (`store.json`). Accounts, the whitelist and refresh tokens are small and
/// shared; per-user workspace data lives in the per-user SQLite DB instead
/// (spec 07-workspace).
#[derive(Default, Serialize, Deserialize)]
pub struct Store {
	#[serde(default)]
	pub users: Vec<User>,
	#[serde(default)]
	pub whitelist: Whitelist,
	#[serde(default)]
	pub refresh_tokens: Vec<RefreshTokenRecord>,
	#[serde(skip)]
	path: Option<SafePath>,
}

impl Store {
	/// Load the store from `path`. The path is kept so [`Store::save`] can
	/// persist mutations back to the same file.
	pub fn load(path: SafePath) -> Result<Self> {
		let mut store: Store = serde_json::from_slice(&read_file(&path)?)
			.map_err(|e| Error::Config(format!("Failed to parse store: {}", e)))?;
		store.path = Some(path);
		Ok(store)
	}

	/// Persist the store back to its file.
	pub fn save(&self) -> Result<()> {
		let path = self
			.path
			.as_ref()
			.ok_or_else(|| Error::Config("store path must be set by Store::load".to_string()))?;
		let content = serde_json::to_vec_pretty(self)
			.map_err(|e| Error::Config(format!("Failed to serialize store: {}", e)))?;
		write_file(path, &content)
	}
}
