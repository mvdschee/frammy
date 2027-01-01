use super::{Access, MountPoint, VirtualFs};
use crate::{
	Error, Result,
	config::{STORE_DB_FILE, STORE_KEY_FILE},
	core::{
		handlers::{
			artifact::artifacts::{add_artifact_link, artifact_dir, create_artifact},
			chat::conversations::{create_conversation, workspace_dir},
			project::projects as project_handlers,
		},
		models::{
			artifact::artifacts::{Artifact, ArtifactKind, ArtifactTitle, CreateArtifactPayload},
			auth::UserId,
			chat::conversations::{Container, CreateConversationPayload},
			config::{DataDir, StorageLimits},
			filesystem::{RelativePath, SafePath},
			project::projects::{CreateProjectPayload, Project, ProjectTitle},
			providers::keys::ProviderId,
			settings::AllowedModel,
		},
	},
	repository::db::Database,
	utils::{TestDir, seed_openrouter_settings, seed_user},
};

fn open_db(name: &str) -> Result<(Database, DataDir, TestDir)> {
	let dir = TestDir::named(name)?;
	let dir_str = dir.path_str();
	let db = Database::open(
		&SafePath::new(&format!("{dir_str}/{STORE_DB_FILE}"))?,
		&SafePath::new(&format!("{dir_str}/{STORE_KEY_FILE}"))?,
	)?;
	seed_openrouter_settings(&db)?;
	let data_dir = DataDir::try_new(&dir_str)?;
	Ok((db, data_dir, dir))
}

fn create_artifact_with(
	db: &Database,
	data_dir: &DataDir,
	user: UserId,
	title: &str,
	kind: ArtifactKind,
) -> Result<Artifact> {
	create_artifact(
		db,
		data_dir,
		&StorageLimits::defaults(),
		user,
		CreateArtifactPayload {
			title: ArtifactTitle::try_new(title)?,
			kind,
		},
	)
}

fn create_project(db: &Database, data_dir: &DataDir, user: UserId, title: &str) -> Result<Project> {
	project_handlers::create_project(
		db,
		data_dir,
		&StorageLimits::defaults(),
		user,
		CreateProjectPayload {
			title: ProjectTitle::try_new(title)?,
			description: None,
			instruction: None,
		},
	)
}

fn create_chat(
	db: &Database,
	user: UserId,
	artifact_id: Option<crate::core::models::artifact::artifacts::ArtifactId>,
	container: Option<Container>,
) -> Result<crate::core::models::chat::conversations::Conversation> {
	create_conversation(
		db,
		user,
		CreateConversationPayload {
			title: None,
			private: None,
			provider: ProviderId::try_new("openrouter")?,
			model: AllowedModel::try_new("openai/gpt-4o-mini")?,
			effort: None,
			artifact_id,
			container,
		},
	)
}

#[test]
fn plain_chat_mounts_root_and_readonly_attachments() -> Result<()> {
	let (db, data_dir, _dir) = open_db("frammy-virtual-fs-plain")?;
	let user = seed_user(&db, UserId::new());
	let chat = create_chat(&db, user, None, None)?;
	let fs = VirtualFs::for_conversation(&db, &data_dir, user, &chat)?;

	let workspace = workspace_dir(&data_dir, user, chat.id)?;
	let points: Vec<MountPoint> = fs.mounts().iter().map(|mount| mount.point).collect();
	assert_eq!(points, vec![MountPoint::Root, MountPoint::Attachments]);
	assert_eq!(fs.mount(MountPoint::Root).expect("root").root.as_str(), workspace.as_str());
	assert_eq!(
		fs.mount(MountPoint::Attachments).expect("attachments").root.as_str(),
		format!("{}/attachments", workspace.as_str())
	);
	assert_eq!(fs.mount(MountPoint::Attachments).expect("attachments").access, Access::ReadOnly);

	// a chat file resolves at the root
	let resolved = fs.resolve(&RelativePath::try_new("index.html")?)?;
	assert_eq!(resolved.point, MountPoint::Root);
	assert_eq!(resolved.relative.as_str(), "index.html");
	assert_eq!(resolved.root.as_str(), workspace.as_str());

	// an upload resolves under the attachments mount
	let resolved = fs.resolve(&RelativePath::try_new("attachments/preview.html")?)?;
	assert_eq!(resolved.point, MountPoint::Attachments);
	assert_eq!(resolved.relative.as_str(), "preview.html");
	assert!(fs.resolve_writable(&RelativePath::try_new("attachments/preview.html")?).is_err());

	// a mount that is not linked falls through to the chat root
	let resolved = fs.resolve(&RelativePath::try_new("project/notes.txt")?)?;
	assert_eq!(resolved.point, MountPoint::Root);
	assert_eq!(resolved.relative.as_str(), "project/notes.txt");

	// the primary work folder is the chat root
	assert_eq!(fs.primary_mount().point, MountPoint::Root);
	Ok(())
}

#[test]
fn project_chat_mounts_project_read_write_and_readonly_when_artifact_linked() -> Result<()> {
	let (db, data_dir, _dir) = open_db("frammy-virtual-fs-project")?;
	let user = seed_user(&db, UserId::new());
	let project = create_project(&db, &data_dir, user, "Voorra")?;
	let design = create_artifact_with(&db, &data_dir, user, "Design", ArtifactKind::Design)?;
	let project_folder = project_handlers::project_dir(&data_dir, user, project.id)?;
	let artifact_folder = artifact_dir(&data_dir, user, design.id)?;

	let in_project = create_chat(&db, user, None, Some(Container::Project(project.id)))?;
	let fs = VirtualFs::for_conversation(&db, &data_dir, user, &in_project)?;
	let resolved = fs.resolve(&RelativePath::try_new("project/notes.txt")?)?;
	assert_eq!(resolved.point, MountPoint::Project);
	assert_eq!(resolved.root.as_str(), project_folder.as_ref().as_str());
	assert!(resolved.access.can_write());
	assert!(fs.resolve_writable(&RelativePath::try_new("project/new.txt")?).is_ok());
	assert_eq!(fs.primary_mount().point, MountPoint::Project);

	let in_both = create_chat(&db, user, Some(design.id), Some(Container::Project(project.id)))?;
	let fs = VirtualFs::for_conversation(&db, &data_dir, user, &in_both)?;
	let resolved = fs.resolve(&RelativePath::try_new("project/notes.txt")?)?;
	assert_eq!(resolved.point, MountPoint::Project);
	assert_eq!(resolved.access, Access::ReadOnly);
	assert!(fs.resolve_writable(&RelativePath::try_new("project/notes.txt")?).is_err());
	let resolved = fs.resolve(&RelativePath::try_new("artifact/index.html")?)?;
	assert_eq!(resolved.point, MountPoint::Artifact);
	assert_eq!(resolved.root.as_str(), artifact_folder.as_ref().as_str());
	assert!(fs.resolve_writable(&RelativePath::try_new("artifact/index.html")?).is_ok());
	assert_eq!(fs.primary_mount().point, MountPoint::Artifact);
	Ok(())
}

#[test]
fn design_chat_mounts_its_linked_design_system_readonly() -> Result<()> {
	let (db, data_dir, _dir) = open_db("frammy-virtual-fs-design")?;
	let user = seed_user(&db, UserId::new());
	let design = create_artifact_with(&db, &data_dir, user, "Design", ArtifactKind::Design)?;
	let system = create_artifact_with(&db, &data_dir, user, "Brand", ArtifactKind::DesignSystem)?;
	let system_folder = artifact_dir(&data_dir, user, system.id)?;
	let chat = create_chat(&db, user, Some(design.id), None)?;

	// no link yet: no /design_system mount
	let fs = VirtualFs::for_conversation(&db, &data_dir, user, &chat)?;
	assert!(fs.mount(MountPoint::DesignSystem).is_none());
	let resolved = fs.resolve(&RelativePath::try_new("design_system/tokens.css")?)?;
	assert_eq!(resolved.point, MountPoint::Root);

	// linked: read-only at /design_system
	add_artifact_link(&db, user, design.id, system.id)?;
	let fs = VirtualFs::for_conversation(&db, &data_dir, user, &chat)?;
	let resolved = fs.resolve(&RelativePath::try_new("design_system/tokens.css")?)?;
	assert_eq!(resolved.point, MountPoint::DesignSystem);
	assert_eq!(resolved.root.as_str(), system_folder.as_ref().as_str());
	assert_eq!(resolved.relative.as_str(), "tokens.css");
	assert_eq!(resolved.access, Access::ReadOnly);
	assert!(fs.resolve_writable(&RelativePath::try_new("design_system/tokens.css")?).is_err());
	// the design's own folder stays writable
	assert!(fs.resolve_writable(&RelativePath::try_new("artifact/index.html")?).is_ok());
	Ok(())
}

#[test]
fn design_system_chat_owns_its_writable_design_system_mount() -> Result<()> {
	let (db, data_dir, _dir) = open_db("frammy-virtual-fs-system")?;
	let user = seed_user(&db, UserId::new());
	let system = create_artifact_with(&db, &data_dir, user, "Brand", ArtifactKind::DesignSystem)?;
	let system_folder = artifact_dir(&data_dir, user, system.id)?;
	let chat = create_chat(&db, user, Some(system.id), None)?;

	let fs = VirtualFs::for_conversation(&db, &data_dir, user, &chat)?;
	let resolved = fs.resolve(&RelativePath::try_new("design_system/tokens.css")?)?;
	assert_eq!(resolved.point, MountPoint::DesignSystem);
	assert_eq!(resolved.root.as_str(), system_folder.as_ref().as_str());
	assert!(resolved.access.can_write());
	assert!(fs.mount(MountPoint::Artifact).is_none());
	assert_eq!(fs.primary_mount().point, MountPoint::DesignSystem);
	Ok(())
}

#[test]
fn mounts_need_one_root_and_no_duplicate_points() -> Result<()> {
	let root = SafePath::new("/data/u/workspaces/c")?;
	let attachments = SafePath::new("/data/u/workspaces/c/attachments")?;
	let root_only = vec![super::Mount {
		point: MountPoint::Root,
		root: root.clone(),
		access: Access::ReadWrite,
	}];
	assert!(VirtualFs::try_new(root_only.clone()).is_ok());

	let no_root = vec![super::Mount {
		point: MountPoint::Attachments,
		root: attachments.clone(),
		access: Access::ReadOnly,
	}];
	assert!(matches!(VirtualFs::try_new(no_root), Err(Error::Chat(_))));

	let duplicate = vec![
		super::Mount {
			point: MountPoint::Root,
			root: root.clone(),
			access: Access::ReadWrite,
		},
		super::Mount {
			point: MountPoint::Root,
			root,
			access: Access::ReadWrite,
		},
	];
	assert!(matches!(VirtualFs::try_new(duplicate), Err(Error::Chat(_))));
	Ok(())
}
