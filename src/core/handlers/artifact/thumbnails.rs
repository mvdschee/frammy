//! Stored artifact card thumbnails: a screenshot kept next to the artifact's
//! files as `.thumbnail.png`, captured on request when missing or stale.
//!
//! Freshness comes from file mtimes, not a timer or a dirty flag: the newest
//! non-hidden source file is compared with the stored thumbnail's own mtime.
//! Every writer (tools, bash, manual edits) updates a source mtime, so an
//! unchanged artifact is served from disk without starting a browser and a
//! changed one recaptures once on the next request.

use super::artifacts::{artifact_dir, load_owned_artifact};
use crate::repository::db::Database;
use crate::{
	Error, Result,
	core::{
		handlers::{
			filesystem::{self, ConfinedDir},
			storage::UserStorage,
		},
		models::{
			artifact::artifacts::ArtifactId,
			auth::UserId,
			config::{DataDir, StorageLimits},
			filesystem::{ArtifactPath, RelativePath},
		},
	},
	services::screenshot::{self, ScreenshotHeight, ScreenshotWidth},
};
use chrono::{DateTime, Utc};

/// Reserved hidden file in an artifact folder holding its card thumbnail.
pub const THUMBNAIL_FILE: &str = ".thumbnail.png";

const INDEX_FILE: &str = "index.html";
const THUMBNAIL_WIDTH: u32 = 960;
const THUMBNAIL_HEIGHT: u32 = 600;
/// Bound on the artifact folder walk for the freshness check.
const MAX_SOURCE_ENTRIES: usize = 10_000;
/// Bound on reading a stored PNG back (same cap as `render_preview`).
const MAX_THUMBNAIL_BYTES: u64 = 5 * 1024 * 1024;

/// One artifact's rendered card image.
pub struct Thumbnail {
	pub png: Vec<u8>,
}

/// Loads the stored thumbnail when it is current, otherwise captures the
/// artifact's `index.html` and stores the result. Ownership failures stay
/// `Err`; a missing artifact folder or page, no browser/sandbox, and capture
/// or store failures read as `Ok(None)` so the card keeps its placeholder.
pub fn load_or_capture_thumbnail(
	db: &Database,
	data_dir: &DataDir,
	limits: &StorageLimits,
	user_id: UserId,
	artifact_id: ArtifactId,
) -> Result<Option<Thumbnail>> {
	let artifact = load_owned_artifact(db, user_id, artifact_id)?;
	let folder = artifact_dir(data_dir, artifact.user_id, artifact.id)?;
	let Some(dir) = ConfinedDir::try_open_trusted(folder.as_ref())? else {
		return Ok(None);
	};

	let newest_source = filesystem::newest_regular_modified_from(&dir, MAX_SOURCE_ENTRIES)?;
	if let Some(newest_source) = newest_source
		&& let Some(png) = load_fresh_thumbnail(&dir, newest_source)
	{
		return Ok(Some(Thumbnail {
			png,
		}));
	}

	let index_relative = filesystem::validate_relative(INDEX_FILE)?;
	if dir.regular_metadata(&index_relative).is_err() {
		return Ok(None);
	}
	let page = filesystem::safe_path(folder.as_ref().as_str(), INDEX_FILE)?;
	let width = ScreenshotWidth::try_new(THUMBNAIL_WIDTH)?;
	let height = ScreenshotHeight::try_new(THUMBNAIL_HEIGHT)?;
	let png = match screenshot::capture(&page, folder.as_ref(), width, height) {
		Ok(shot) => shot.png,
		Err(error) => {
			tracing::warn!(
				"artifact thumbnail capture failed (artifact {artifact_id}): {}",
				error.label()
			);
			return Ok(None);
		},
	};

	// If a source file changed while Chrome was rendering, do not stamp this
	// capture as current: the next request sees the newer source and recaptures.
	let unchanged = filesystem::newest_regular_modified_from(&dir, MAX_SOURCE_ENTRIES)
		.is_ok_and(|newest| newest == newest_source);
	if unchanged && let Err(error) = store_thumbnail(data_dir, limits, user_id, &folder, &png) {
		tracing::warn!(
			"artifact thumbnail store failed (artifact {artifact_id}): {}",
			error.label()
		);
	}
	Ok(Some(Thumbnail {
		png,
	}))
}

/// The stored thumbnail when it is a regular file at least as new as the
/// newest source file; any read failure falls through to capture.
fn load_fresh_thumbnail(dir: &ConfinedDir, newest_source: DateTime<Utc>) -> Option<Vec<u8>> {
	let relative = RelativePath::try_new(THUMBNAIL_FILE).ok()?;
	let modified = dir.modified(&relative).ok()?;
	if modified < newest_source {
		return None;
	}
	dir.read_bounded(&relative, MAX_THUMBNAIL_BYTES).ok()
}

/// Stores the PNG under the account's storage lock and quota, in the
/// artifact's own folder.
fn store_thumbnail(
	data_dir: &DataDir,
	limits: &StorageLimits,
	user_id: UserId,
	folder: &ArtifactPath,
	png: &[u8],
) -> Result<()> {
	let storage = UserStorage::for_user(data_dir, user_id, limits)?;
	let folder_relative = storage.relative_to(folder.as_ref())?;
	let thumbnail_relative = folder_relative.join(&RelativePath::try_new(THUMBNAIL_FILE)?)?;
	storage.with_lock(|guard| {
		guard.write_file(&thumbnail_relative, png)?;
		Ok(())
	})
}

#[cfg(test)]
#[path = "thumbnails.test.rs"]
mod test;
