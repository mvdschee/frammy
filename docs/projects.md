# Chat groups and projects

How chats are organized in the sidebar, how a project shares an instruction and
a working folder across its chats, and how artifacts fit in. Read this before
touching conversation filing, the project system prompt blocks or the project
routes.

## Groups vs projects

- **Group**: a plain named sidebar folder (`chat_groups`). It carries no shared
  state: the chat does not know it has siblings, and the group changes nothing
  in the system prompt, workspace or context. Deleting a group unlinks its
  chats.
- **Project**: a shared context container (`projects`). It has a title, a short
  description, a project instruction, and a shared working folder at
  `{data_dir}/{user_id}/projects/{project_id}`. All chats in the project read
  and write that folder (unless an artifact link takes over the workspace; see
  below), and every chat gets the project instruction and the project files
  index in its system prompt.

## Filing invariants

- A chat is in **at most one** of a group or a project: `conversations.group_id`
  and `conversations.project_id` are mutually exclusive, enforced by
  `Container::try_new` (`src/core/models/chat/conversations.rs`). Moving a chat
  into one replaces the other slot; clearing the active slot unfiles it.
- **Artifact links are independent** and may coexist with a group or a project
  (`conversations.artifact_id`). Group + artifact is organization on top of the
  design workspace; project + artifact keeps the design workspace and adds the
  project's instruction and read-only access to the project folder.
- The wire shape of a conversation stays flat: `artifact_id`, `group_id`,
  `project_id`.

## Workspace precedence

`tool_roots` (`src/core/handlers/chat/conversations.rs`) picks the file-tool
workspace in this order:

1. **Artifact folder** when `artifact_id` is set (the design preview needs it).
2. **Project folder** when `project_id` is set.
3. The conversation's own workspace otherwise.

Attachments (uploaded images and files) always stay in the conversation
workspace (`{data_dir}/{user_id}/workspaces/{conversation_id}/attachments/`),
never in the project folder: they are message-scoped, shown to the model as
multimodal message content (images as image parts, files as text or metadata
parts), and images reachable by `view_image` through the attachments root.

An artifact-linked chat inside a project keeps the artifact folder as its
workspace and gets one extra read-only tool, `read_project_file`, to read the
project folder. Plain project chats use the existing workspace tools on the
project folder. The prompt block differs accordingly
(`PROJECT_SHARED_WORKSPACE` vs `PROJECT_READONLY_FILES`).

## System prompt (`send_message`)

Order in the system prompt, general to specific (`build_system_prompt`):

1. Workspace base prompt (or the artifact section when artifact-linked).
2. `CROSS_CHAT_TOOLS`.
3. Account block: `## User instruction` (always, when set), then
   `## User memories` (account-wide, unchanged).
4. Project block: `## Project` with the project title and the shared-workspace
   or read-only-files statement, then `## Project instruction` (when set), then
   the `## Project files` index — up to `PROJECT_FILES_PROMPT_MAX` relative
   paths in the project folder (dot entries and symlinks skipped), read on
   demand.

Project content is rebuilt per send, never stored as a message. Compaction,
title generation, memory extraction and instruction gather do not see project
content; summaries carry messages, not standing rules. Token accounting
(`estimate_tokens`, `hard_cap_check`) never counted the system prompt and still
does not; project additions are bounded (instruction 8000 chars, files index
capped).

## Shared folder and project files

- The folder is provisioned on project create (`create_project`), before the
  row is inserted, like an artifact folder; a failed insert removes the
  folder again.
- Project files are written by the chats' file tools and uploaded from the
  project page. The project page lists them, uploads files, and downloads
  single files through:
  - `GET /projects/{id}/files` — `ProjectFileEntry { path, size }`, capped.
  - `POST /projects/{id}/files` — multipart upload of one file into the root
    of the folder; the file name is validated (`ProjectFileName`), capped at
    `MAX_UPLOAD_BYTES`, and replaces an existing file of the same name.
  - `GET /projects/{id}/files/{*path}` — confined read, same rules as the
    conversation workspace file route (`serve_file_under`).
- Deleting a project unlinks its chats and deletes the row; the folder is
  removed by the durable purge job after the 24-hour trash retention window
  (the same lifecycle as deleted conversation workspaces and artifact
  folders). A failed project-create insert compensates by removing the
  freshly provisioned folder; the orphan scanner catches anything left
  behind after a 24-hour grace period, without following symlinks.

## Project context documents (not built yet)

Uploaded reference documents (PDF / docx / text) for a project are planned but
not implemented in this phase. The intended shape: upload endpoint that
extracts UTF-8 text into `projects/{id}/context/{doc_id}.txt`, a metadata table,
and a `## Project context` index in the prompt with on-demand reads via the
project file tools. PDF and docx extraction need dependency research first (the
existing `zip` crate covers docx unzipping; PDF needs a text-extraction crate).

## Cross-chat search ranking

`CONVERSATIONS_SEARCH_BY_USER` orders matches by: current artifact link → current
project → current group → newest activity (before the `CHAT_SEARCH_MAX_RESULTS`
cut-off). `ToolContext` carries `artifact_id`, `project_id` and `group_id` so the
mark in the formatted results matches the current chat's filing.

## API surface

| Method + path | Purpose | Rate tier |
|---|---|---|
| `GET /groups`, `POST /groups` | list / create | Minimal / Low |
| `PATCH /groups/{id}`, `DELETE /groups/{id}` | rename / unlink + delete | Low |
| `GET /projects`, `POST /projects` | list / create (provisions folder) | Minimal / Low |
| `GET /projects/{id}`, `PATCH /projects/{id}`, `DELETE /projects/{id}` | get / title+description+instruction / unlink + delete | Minimal / Low / Low |
| `GET /projects/{id}/files`, `GET /projects/{id}/files/{*path}` | list / serve | Minimal |
| `POST /projects/{id}/files` | upload file | Low |

Moving a chat uses the existing `PATCH /conversations/{id}` with a single
tagged `container` value: absent leaves it unchanged; `{"kind":"group","id":"…"}`
and `{"kind":"project","id":"…"}` file it (each replaces the other slot by
construction), and `{"kind":"unfiled"}` unfiles it. `POST /conversations` takes
the same `container` value optionally.

## Frontend

- Sidebar (`shared/layouts/Sidebar.vue`): collapsible project and group
  sections around chats, section menus (open project, new chat, rename, delete),
  per-chat "Move to…" (`features/chat/components/MoveDialog.vue`), and the
  Projects nav row. Groups and projects load alongside conversations; unassigned
  chats (and chats whose container is not loaded yet) stay in the unfiled list.
- Projects library `/projects` (`features/projects/pages/ProjectsPage.vue`) and
  project home `/projects/:id` (`ProjectPage.vue`): title/description, composer
  that starts chats inside the project, recent chats, and the Instructions
  and Shared files panels.
- A chat inside a project shows a project link chip in the chat topbar.
- Starting a chat from a project passes `project_id` explicitly; a group or
  project picked in the sidebar section menu for a new chat travels through
  `useChat().pendingGroup` / `pendingProject` (hero composer chips).
