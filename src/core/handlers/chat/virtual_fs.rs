//! Virtual filesystem: one path namespace for a chat's file tools.
//!
//! The chat workspace is the root and the chat's links appear as fixed mount
//! folders, so the model always knows where a file lives:
//! `/`, `/attachments/`, `/project/`, `/artifact/`, `/design_system/`.

use crate::{
	Error, Result,
	core::{
		handlers::{
			artifact::artifacts as artifact_handlers, filesystem,
			project::projects as project_handlers,
		},
		models::{
			artifact::artifacts::ArtifactKind,
			auth::UserId,
			chat::conversations::Conversation,
			config::DataDir,
			filesystem::{RelativePath, SafePath},
		},
	},
	repository::db::Database,
};

use super::conversations::workspace_dir;

/// One fixed mount segment of the virtual filesystem. The chat workspace is
/// [`MountPoint::Root`]; every other point is selected by its segment name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MountPoint {
	Root,
	Attachments,
	Project,
	Artifact,
	DesignSystem,
}

impl MountPoint {
	/// The path segment that selects this mount; `None` for the root.
	pub fn segment(self) -> Option<&'static str> {
		match self {
			Self::Root => None,
			Self::Attachments => Some("attachments"),
			Self::Project => Some("project"),
			Self::Artifact => Some("artifact"),
			Self::DesignSystem => Some("design_system"),
		}
	}

	/// Parses a first path segment into a non-root mount point.
	pub fn from_segment(segment: &str) -> Option<Self> {
		match segment {
			"attachments" => Some(Self::Attachments),
			"project" => Some(Self::Project),
			"artifact" => Some(Self::Artifact),
			"design_system" => Some(Self::DesignSystem),
			_ => None,
		}
	}
}

/// Whether paths on a mount may be written through the file tools.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
	ReadOnly,
	ReadWrite,
}

impl Access {
	pub fn can_write(self) -> bool {
		matches!(self, Self::ReadWrite)
	}
}

/// One mount: a fixed virtual folder backed by a real directory. Every root
/// is a validated `SafePath`, so path resolution never reaches outside the
/// account's storage.
#[derive(Debug, Clone)]
pub struct Mount {
	pub point: MountPoint,
	pub root: SafePath,
	pub access: Access,
}

/// A virtual path resolved onto one mount's real directory.
#[derive(Debug, Clone)]
pub struct ResolvedPath {
	pub point: MountPoint,
	pub root: SafePath,
	pub relative: RelativePath,
	pub access: Access,
}

/// The chat's virtual filesystem: the root plus the mounts its links provide.
#[derive(Debug, Clone)]
pub struct VirtualFs {
	root: SafePath,
	mounts: Vec<Mount>,
}

impl VirtualFs {
	/// Builds one mount list, refusing a duplicate point or a missing root so
	/// every resolved path always lands on exactly one directory.
	pub fn try_new(mounts: Vec<Mount>) -> Result<Self> {
		for (index, mount) in mounts.iter().enumerate() {
			if mounts[..index].iter().any(|earlier| earlier.point == mount.point) {
				return Err(Error::Chat(format!("duplicate filesystem mount: {:?}", mount.point)));
			}
		}
		let root = mounts
			.iter()
			.find(|mount| mount.point == MountPoint::Root)
			.map(|mount| mount.root.clone())
			.ok_or_else(|| Error::Chat("the chat filesystem has no root mount".to_string()))?;
		Ok(Self {
			root,
			mounts,
		})
	}

	/// The mounts a chat sees, derived from its own workspace and its links:
	/// `/` is the chat workspace, `/attachments` its uploads (read-only),
	/// `/project` its shared project folder (read-only while the chat works in
	/// an artifact), `/artifact` its design folder and `/design_system` either
	/// its own design-system folder or the single design system linked to its
	/// design (read-only).
	pub fn for_conversation(
		db: &Database,
		data_dir: &DataDir,
		user_id: UserId,
		conversation: &Conversation,
	) -> Result<Self> {
		let chat_workspace = workspace_dir(data_dir, user_id, conversation.id)?;
		let chat_root: SafePath = chat_workspace.as_ref().clone();
		let attachments_root = filesystem::safe_path(chat_root.as_str(), "attachments")?;

		let mut mounts = vec![
			Mount {
				point: MountPoint::Root,
				root: chat_root,
				access: Access::ReadWrite,
			},
			Mount {
				point: MountPoint::Attachments,
				root: attachments_root,
				access: Access::ReadOnly,
			},
		];

		if let Some(project_id) = conversation.container.project() {
			let folder = project_handlers::project_dir(data_dir, user_id, project_id)?;
			let access = if conversation.artifact_id.is_some() {
				Access::ReadOnly
			} else {
				Access::ReadWrite
			};
			mounts.push(Mount {
				point: MountPoint::Project,
				root: folder.as_ref().clone(),
				access,
			});
		}

		if let Some(artifact_id) = conversation.artifact_id {
			let artifact = artifact_handlers::load_owned_artifact(db, user_id, artifact_id)?;
			let folder = artifact_handlers::artifact_dir(data_dir, user_id, artifact.id)?;
			let point = match artifact.kind {
				ArtifactKind::Design => MountPoint::Artifact,
				ArtifactKind::DesignSystem => MountPoint::DesignSystem,
			};
			mounts.push(Mount {
				point,
				root: folder.as_ref().clone(),
				access: Access::ReadWrite,
			});

			if artifact.kind == ArtifactKind::Design {
				let linked = artifact_handlers::resolve_linked_artifacts(
					db,
					data_dir,
					user_id,
					artifact.id,
				)?;
				for target in linked {
					if target.kind == ArtifactKind::DesignSystem
						&& !mounts.iter().any(|mount| mount.point == MountPoint::DesignSystem)
					{
						mounts.push(Mount {
							point: MountPoint::DesignSystem,
							root: target.folder,
							access: Access::ReadOnly,
						});
					}
				}
			}
		}

		Self::try_new(mounts)
	}

	pub fn mounts(&self) -> &[Mount] {
		&self.mounts
	}

	/// The chat workspace directory backing `/`.
	pub fn root(&self) -> &SafePath {
		&self.root
	}

	pub fn mount(&self, point: MountPoint) -> Option<&Mount> {
		self.mounts.iter().find(|mount| mount.point == point)
	}

	/// The mount work is centred on: the chat's artifact, its own design
	/// system, a writable project folder, or the chat root, in that order.
	pub fn primary_mount(&self) -> &Mount {
		for point in
			[MountPoint::Artifact, MountPoint::DesignSystem, MountPoint::Project, MountPoint::Root]
		{
			if let Some(mount) = self.mount(point)
				&& mount.access.can_write()
			{
				return mount;
			}
		}
		&self.mounts[0]
	}

	/// Resolves one virtual path: a leading segment matching a present mount
	/// goes there, everything else goes to the chat root.
	pub fn resolve(&self, path: &RelativePath) -> Result<ResolvedPath> {
		let raw = path.as_str();
		let (first, rest) = match raw.split_once('/') {
			Some((first, rest)) => (first, rest),
			None => (raw, ""),
		};
		if let Some(point) = MountPoint::from_segment(first)
			&& let Some(mount) = self.mount(point)
		{
			return Ok(ResolvedPath {
				point,
				root: mount.root.clone(),
				relative: RelativePath::try_new(rest)?,
				access: mount.access,
			});
		}
		let root = self
			.mount(MountPoint::Root)
			.ok_or_else(|| Error::Chat("the chat filesystem has no root mount".to_string()))?;
		Ok(ResolvedPath {
			point: MountPoint::Root,
			root: root.root.clone(),
			relative: path.clone(),
			access: root.access,
		})
	}

	/// The `## Files` section body: one line per mount, naming its virtual
	/// path, what lives there and whether it can be written. Shared by the
	/// system prompt so the prompt and the tools never drift apart.
	pub fn prompt_section(&self) -> String {
		self.mounts
			.iter()
			.map(|mount| {
				let path = match mount.point.segment() {
					Some(segment) => format!("/{segment}/"),
					None => "/".to_string(),
				};
				let purpose = match mount.point {
					MountPoint::Root => "files this chat creates",
					MountPoint::Attachments => "files the user uploaded to this chat",
					MountPoint::Project => "the project's shared folder",
					MountPoint::Artifact => "this design's files",
					MountPoint::DesignSystem => "the design system's files",
				};
				let access = if mount.access.can_write() {
					"read/write"
				} else {
					"read-only"
				};
				format!("- {path} — {purpose} ({access})")
			})
			.collect::<Vec<_>>()
			.join("\n")
	}

	/// [`Self::resolve`] for a write: read-only mounts are refused.
	pub fn resolve_writable(&self, path: &RelativePath) -> Result<ResolvedPath> {
		let resolved = self.resolve(path)?;
		if !resolved.access.can_write() {
			let mount = match resolved.point.segment() {
				Some(segment) => format!("/{segment}"),
				None => "/".to_string(),
			};
			return Err(Error::Chat(format!(
				"{path} is read-only: {mount} cannot be written from this chat"
			)));
		}
		Ok(resolved)
	}
}

#[cfg(test)]
#[path = "virtual_fs.test.rs"]
mod tests;
