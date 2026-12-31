use crate::{
	Error, Result,
	core::models::{
		TITLE_MAX_CHARS,
		auth::{JwtId, SessionVersion, UnixSeconds, UserId},
		chat::conversations::ConversationId,
		filesystem::SafePath,
	},
	id_newtype, newtype,
	repository::row::{row_datetime, row_uuid, row_uuid_opt},
	safe_newtype,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

// --- IDs ---

id_newtype!(
	/// One artifact's id; also the name of its folder under
	/// `{data_dir}/{user_id}/artifacts/`.
	ArtifactId
);

// --- Title ---

newtype!(
	/// An artifact title: trimmed, non-empty, bounded. Construction is the
	/// validation — creates and renames both go through `try_new`.
	ArtifactTitle(String),
	derive(Serialize, Eq)
);

impl ArtifactTitle {
	pub fn try_new(raw: &str) -> Result<Self> {
		let title = raw.trim();
		if title.is_empty() {
			return Err(Error::Artifact("title must not be empty".to_string()));
		}
		if title.chars().count() > TITLE_MAX_CHARS {
			return Err(Error::Artifact(format!(
				"title must not exceed {TITLE_MAX_CHARS} characters"
			)));
		}
		Ok(Self(title.to_string()))
	}
}

impl<'de> Deserialize<'de> for ArtifactTitle {
	fn deserialize<D: serde::Deserializer<'de>>(
		deserializer: D,
	) -> std::result::Result<Self, D::Error> {
		let s = String::deserialize(deserializer)?;
		ArtifactTitle::try_new(&s).map_err(serde::de::Error::custom)
	}
}

// --- Kind ---

/// What an artifact is. `writing` is still reserved and rejected until its
/// phase lands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactKind {
	Design,
	DesignSystem,
}

impl ArtifactKind {
	/// Construction is the validation: only the supported kinds parse, so an
	/// unknown kind cannot exist in memory or decode from a row.
	pub fn try_new(raw: &str) -> Result<Self> {
		match raw {
			"design" => Ok(Self::Design),
			"design_system" => Ok(Self::DesignSystem),
			_ => Err(Error::Artifact(format!("invalid artifact kind: {raw}"))),
		}
	}

	pub fn as_str(&self) -> &'static str {
		match self {
			Self::Design => "design",
			Self::DesignSystem => "design_system",
		}
	}
}

impl<'de> Deserialize<'de> for ArtifactKind {
	fn deserialize<D: serde::Deserializer<'de>>(
		deserializer: D,
	) -> std::result::Result<Self, D::Error> {
		let s = String::deserialize(deserializer)?;
		ArtifactKind::try_new(&s).map_err(serde::de::Error::custom)
	}
}

// --- Preview token ---

safe_newtype! {
	/// Opaque preview token (a short-lived JWT) presented in the preview
	/// cookie. Never logged or displayed.
	PreviewToken
}

/// Claims of a preview token: scoped to one user and one artifact, and
/// audience-marked so it cannot be replayed as a session access token.
#[derive(Clone, Serialize, Deserialize)]
pub struct PreviewClaims {
	pub sub: UserId,
	pub art: ArtifactId,
	pub aud: String,
	pub exp: UnixSeconds,
	pub iat: UnixSeconds,
	pub jti: JwtId,
	/// The user's session generation at mint time; required so old preview
	/// tokens fail closed and a password reset invalidates live previews.
	pub sv: SessionVersion,
}

/// A freshly minted preview token plus its id, which the web layer stores as
/// the artifact's single live preview token.
pub struct MintedPreviewToken {
	pub token: PreviewToken,
	pub jti: JwtId,
}

/// A verified preview token's owner, id, and session generation.
pub struct VerifiedPreviewToken {
	pub user_id: UserId,
	pub jti: JwtId,
	pub session_version: SessionVersion,
}

// --- Preview media types ---

/// Content type for serving one artifact file to the preview iframe: keyed by
/// the file's extension so HTML, CSS and JS are typed correctly (the generic
/// share-file sniffing has no web types). Unknown extensions fall back to
/// `application/octet-stream`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewMediaType {
	Html,
	Css,
	JavaScript,
	Json,
	Svg,
	Png,
	Jpeg,
	Webp,
	Gif,
	Woff,
	Woff2,
	Ttf,
	Mp3,
	Mp4,
	Webm,
	OctetStream,
}

impl PreviewMediaType {
	pub fn for_path(path: &str) -> Self {
		let filename = path.rsplit('/').next().unwrap_or(path);
		let extension =
			filename.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase()).unwrap_or_default();

		match extension.as_str() {
			"html" => Self::Html,
			"css" => Self::Css,
			"js" | "mjs" => Self::JavaScript,
			"json" => Self::Json,
			"svg" => Self::Svg,
			"png" => Self::Png,
			"jpg" | "jpeg" => Self::Jpeg,
			"webp" => Self::Webp,
			"gif" => Self::Gif,
			"woff" => Self::Woff,
			"woff2" => Self::Woff2,
			"ttf" => Self::Ttf,
			"mp3" => Self::Mp3,
			"mp4" => Self::Mp4,
			"webm" => Self::Webm,
			_ => Self::OctetStream,
		}
	}

	pub fn as_str(&self) -> &'static str {
		match self {
			Self::Html => "text/html",
			Self::Css => "text/css",
			Self::JavaScript => "text/javascript",
			Self::Json => "application/json",
			Self::Svg => "image/svg+xml",
			Self::Png => "image/png",
			Self::Jpeg => "image/jpeg",
			Self::Webp => "image/webp",
			Self::Gif => "image/gif",
			Self::Woff => "font/woff",
			Self::Woff2 => "font/woff2",
			Self::Ttf => "font/ttf",
			Self::Mp3 => "audio/mpeg",
			Self::Mp4 => "video/mp4",
			Self::Webm => "video/webm",
			Self::OctetStream => "application/octet-stream",
		}
	}
}

// --- Domain structs ---

/// Most artifact ids one restore request may carry (the chat batch cap).
pub const MAX_BULK_ARTIFACTS: usize = 500;

/// One artifact: a working item the user owns. The row is metadata only; the
/// files live in the folder derived from the id.
#[derive(Debug, Clone, Serialize)]
pub struct Artifact {
	pub id: ArtifactId,
	pub user_id: UserId,
	pub title: ArtifactTitle,
	pub kind: ArtifactKind,
	pub created_at: DateTime<Utc>,
	pub updated_at: DateTime<Utc>,
}

impl Artifact {
	/// `title` and `kind` arrive validated; the id and timestamps are minted
	/// here. The folder on disk is derived from `id` and provisioned by the
	/// create handler.
	pub fn try_new(user_id: UserId, title: ArtifactTitle, kind: ArtifactKind) -> Result<Self> {
		let now = Utc::now();

		Ok(Self {
			id: ArtifactId::new(),
			user_id,
			title,
			kind,
			created_at: now,
			updated_at: now,
		})
	}
}

/// One item in the sidebar list: the artifact itself plus the latest linked
/// non-deleted conversation, so a click opens that chat. No linked chat is
/// `None`.
#[derive(Debug, Clone, Serialize)]
pub struct ArtifactListItem {
	#[serde(flatten)]
	pub artifact: Artifact,
	pub latest_conversation_id: Option<ConversationId>,
}

// --- Request payloads ---

/// One artifact in the trash, as the settings' "recently deleted" section
/// lists it. The `deleted_at` timestamp is when the undo window started; the
/// background purge removes the row and its folder a day later.
#[derive(Debug, Clone, Serialize)]
pub struct TrashedArtifact {
	pub id: ArtifactId,
	pub title: ArtifactTitle,
	pub updated_at: DateTime<Utc>,
	pub deleted_at: DateTime<Utc>,
}

/// Raw request shape for restoring artifacts from the trash (the undo).
#[derive(Debug)]
pub struct BulkArtifactPayload {
	ids: Vec<ArtifactId>,
}

impl BulkArtifactPayload {
	pub fn try_new(ids: Vec<ArtifactId>) -> Result<Self> {
		if ids.len() > MAX_BULK_ARTIFACTS {
			return Err(Error::Artifact(format!(
				"at most {MAX_BULK_ARTIFACTS} artifacts per request"
			)));
		}
		Ok(Self {
			ids,
		})
	}

	pub fn ids(&self) -> &[ArtifactId] {
		&self.ids
	}

	pub fn into_ids(self) -> Vec<ArtifactId> {
		self.ids
	}
}

impl<'de> Deserialize<'de> for BulkArtifactPayload {
	fn deserialize<D: serde::Deserializer<'de>>(
		deserializer: D,
	) -> std::result::Result<Self, D::Error> {
		#[derive(Deserialize)]
		struct Raw {
			ids: Vec<ArtifactId>,
		}
		let raw = Raw::deserialize(deserializer)?;
		Self::try_new(raw.ids).map_err(serde::de::Error::custom)
	}
}

/// Raw request shape for creating an artifact.
#[derive(Debug, Clone, Deserialize)]
pub struct CreateArtifactPayload {
	pub title: ArtifactTitle,
	pub kind: ArtifactKind,
}

/// Raw request shape for renaming an artifact.
#[derive(Debug, Clone, Deserialize)]
pub struct UpdateArtifactPayload {
	pub title: ArtifactTitle,
}

/// The target side of one artifact link: the linked artifact's identity, as
/// the link list and the chat prompt read it. One artifact may link several
/// others, any kind, in either direction between two artifacts.
#[derive(Debug, Clone, Serialize)]
pub struct LinkedArtifactTarget {
	pub id: ArtifactId,
	pub title: ArtifactTitle,
	pub kind: ArtifactKind,
}

/// Raw request shape for creating one artifact link.
#[derive(Debug, Clone, Deserialize)]
pub struct ArtifactLinkPayload {
	pub to_id: ArtifactId,
}

/// Backstop for how many outgoing links one chat injects into its context
/// (and the read tool resolves). The database caps an artifact at one link
/// (migration 0020), so this never binds; it keeps a schema drift from
/// blowing up the prompt size.
pub const MAX_LINKED_INJECTED: usize = 3;

/// One linked artifact as the model context and the read tool see it: the
/// identity injected in the index, plus the folder path the read tool is
/// confined to. Built only for owned, non-deleted targets.
#[derive(Debug, Clone)]
pub struct LinkedArtifact {
	pub id: ArtifactId,
	pub title: ArtifactTitle,
	pub kind: ArtifactKind,
	pub folder: SafePath,
}

// --- Row decoding ---

impl TryFrom<&rusqlite::Row<'_>> for Artifact {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		Ok(Artifact {
			id: row_uuid(row, "id")?.into(),
			user_id: row_uuid(row, "user_id")?.into(),
			title: ArtifactTitle::try_new(&row.get::<_, String>("title")?)?,
			kind: ArtifactKind::try_new(&row.get::<_, String>("kind")?)?,
			created_at: row_datetime(row, "created_at")?,
			updated_at: row_datetime(row, "updated_at")?,
		})
	}
}

impl TryFrom<&rusqlite::Row<'_>> for ArtifactListItem {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		Ok(ArtifactListItem {
			artifact: Artifact::try_from(row)?,
			latest_conversation_id: row_uuid_opt(row, "latest_conversation_id")?
				.map(ConversationId::from),
		})
	}
}

impl TryFrom<&rusqlite::Row<'_>> for TrashedArtifact {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		Ok(TrashedArtifact {
			id: row_uuid(row, "id")?.into(),
			title: ArtifactTitle::try_new(&row.get::<_, String>("title")?)?,
			updated_at: row_datetime(row, "updated_at")?,
			deleted_at: row_datetime(row, "deleted_at")?,
		})
	}
}

impl TryFrom<&rusqlite::Row<'_>> for LinkedArtifactTarget {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		Ok(LinkedArtifactTarget {
			id: row_uuid(row, "id")?.into(),
			title: ArtifactTitle::try_new(&row.get::<_, String>("title")?)?,
			kind: ArtifactKind::try_new(&row.get::<_, String>("kind")?)?,
		})
	}
}

#[cfg(test)]
#[path = "artifacts.test.rs"]
mod tests;
