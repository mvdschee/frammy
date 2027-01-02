# Rules of review

if reviewing here are some rules that are commonly mistaken by agents and they should follow it to keep code consistant.

## rules general

- run `make check` and `cargo test` for backend changes. foxguard issues in `test.rs` can be ignored and can be added with `foxguard baseline` this should never be used to fix issues normale code.
- Container hardening comes from a hardened base image (like reverse-proxy does), never from hand-rolled steps in the Dockerfile (`useradd`, downloaded archives, symlinks, `chown`/`chmod`).
- Files the image needs at runtime from the host (seccomp profile) live in `.docker/` next to the Dockerfile, and `compose.yaml` points there.
- Release notes follow `docs/codebase/release-rules.md`: one screen, user-visible changes only, no novel.

## rules design system

- a design system leads with its rules and foundations, not showpiece pages: the overview holds the concept and general rules (what is part of the design and what is not allowed), then fonts, colour and colour combinations, spacing, shadows, corners, layouts, sizes, and only then components. include a section only when the system actually defines it — no placeholders.

## rules backend (/src)

- logs attribute users by redacted email, never by user id: wherever code holds a `User`, `UserRow`, or `Caller`, log `email.redacted()` (`ma***@***le.org`, see `Email::redacted`); background jobs that hold only a `UserId` resolve once via `auth::redacted_email(db, user_id)` and reuse that string for every line of the run. User ids stay in the database; `TASK_RUNS_RECENT` style admin views join `users` to show the email instead.

- every new endpoint must be added to the single route-policy table (`policy_for` in `src/services/web/route_policy.rs`) with the right rate-limit tier and explicit `BodyLimit` (JSON by default, larger only for uploads/import); register it through the `routes!` macro in `routes/mod.rs`, never a raw `.route(...)`. Unlisted routes fail closed (500), and the coverage test checks both tier and body cap — anything expensive needs the right tier (an LLM round trip wants `High`, an automatic poll `Minimal`).
- keep existing explicit ownership/permission prechecks (`load_owned_*`) when adding transactional SQL guards: the precheck is part of the permission boundary, not redundant boilerplate to remove.
- every account-storage mutation goes through `UserStorage::with_lock` and a `StorageGuard` method (`write_file`, `create_file_new`, `create_dir`, `move_file*`, `delete_*`); never call `std::fs` mutators or `ConfinedDir` mutation methods (`write_atomic`, `create_new`, `create_dir_all`, `rename`, `remove_*`, `set_file_permissions`) directly outside the filesystem/storage layer. Deletes and purges take the same per-user lock; bootstrap store/key files use the filesystem bootstrap helpers. The source guard test in `core/handlers/guards.test.rs` fails CI on bypasses.
- capped request fields and lists keep validation in the type: private fields with `try_new` and a custom `Deserialize` that calls the same check, or a validated newtype with a private inner value. Do not leave public capped fields that struct literals can bypass; add a constructor/cap test for every new batch or list payload (`SendMessagePayload`, `BulkConversationPayload`, `VerifyModelsPayload`, `ImportMemoriesPayload` are the reference shape).
- tools read through the confined bounded helpers, write workspace files only through `StorageGuard`, and bound every output, list, and argument. Image results must travel through `ToolImage::try_new` as `ToolOutput::Image(ToolImage)` — never raw `ToolOutput::Image { ... }` bytes — so per-image validation and the live aggregate budget cannot be skipped.
- every registered tool needs metadata that the registry test checks: unique snake_case name, non-empty trimmed description, and a JSON Schema object with `type: "object"`, declared `properties` with types, `additionalProperties: false`, and `required` names present in `properties`. Update `chat_tools.test.rs` when adding a tool group.
- HTTP error envelopes are generic: `map_error` never echoes an error's inner text to the wire (it can be provider body or validation/user text). Only the machine `code` for a client branch (e.g. `context_hard_cap`) is special — the code decides behavior, not displayed text. Logs keep detail for internal app-owned failures (`internal_error` logs the full Display); content-bearing failures (provider/tool text) log `Error::label()` plus metadata, never the text.
- code in (/core) show never use use plain generic types (String, &str, u32..u64, usize,bool, and others) it needs to have a New type to prevent swapping args or having params that are un verified to be correct or safe to work with. its a bit of extra boilerplate but worth the trade off.
- construction is the validation: a trusted type has exactly one way in (`try_new`) and any custom `Deserialize` impl must run that same check. no unchecked side doors like `From<String>` or a plain `new(String)` on a type whose whole point is the rule it enforces (see `JwtSecret`, `SafePath`, `MemoryPath`).
- a rule that lives in a handler (a length cap, an allowlist, a taxonomy) can be bypassed by every other construction path; the same rule inside the type cannot. if you see a cap or allowlist checked inside a handler, that is the wrong place — move it into the type.
- semantic booleans get a newtype too (`ZeroRetention`, `Enabled`, `KeySet`): a bare `bool` swaps with any other bool and compiles, which is exactly the bug class the newtypes exist to prevent.
- don't strip a trusted type mid-flow, even in private helpers: `verify_password(&PasswordHash)` and `token_hash() -> TokenHash`, not `&str`/`String` with the caller doing `.to_string()` to get in. if a helper forces callers to unwrap a trusted type to pass it, the helper is the gap.
- reuse the macros (`newtype!`, `safe_newtype!`, `id_newtype!`) instead of hand-rolled structs; secrets use `safe_newtype!` and leave only through `expose()` — `grep expose` must find every plaintext escape, and a log line printing a secret without `expose` in the chain is a finding.
- background model calls get only the tools their job needs: compaction, titles, instruction gathering and model verification send an empty tool list; memory extraction gets the three memory tools and nothing else (`chat_tools::memory_tools`), never the full chat registry.
- serde gotcha: a plain `Option<Option<T>>` treats JSON `null` and an absent field the same, so a documented "null clears it" contract is silently broken. when the client clears by sending `null` or `""`, the field needs an explicit `#[serde(with = "...")]` deserializer (see `title_opt` / `effort_opt` in models/chat.rs).
- raw wire values that have a domain enum (`finish_reason`, media types) parse into the enum at the parse boundary, with an `Other(String)` catch-all so a provider inventing a new value degrades instead of failing the stream.
- deliberately-raw is fine, but name it: tool dispatch names, `tool_calls_json` blobs, `ImportedFile.path` stay plain strings because they are wire/edge formats mapped before use — say so in a comment, otherwise a reviewer will "fix" them or a reader will assume they were missed.
- when you flag a convention gap, audit every analogous site in the codebase, not just the flagged one — the gap is a class, not an instance.
- use:: aka imports should be at the top of the file no tokio::task::spawn_blocking, if there is overlap with something else in the current code use task::spawn_blocking but no full inline use imports
- paths are constructed and passed around in core only as `SafePath`-family types (`SafePath`, `RelativePath`, domain wrappers), never as raw `String`/`&str` once validated; `safe_path`/`validate_relative` is lexical validation, not confinement — every filesystem operation goes through a `cap_std::fs::Dir` handle resolved relative to a trusted root.
- filesystem helpers (capped reads, UTF-8 decode, symlink rejection, mtime lookup) live in `core/handlers/filesystem.rs`, not as private helpers in a domain handler — before writing one, check there and reuse it; if a handler-private helper turns out to be generic, move it instead of keeping a second copy.
- don't leak any sensetive user information or document things from a user, replace it with standard values that still convay the same esence.
- never log content, anywhere, at any level: message text, prompts, model replies, tool outputs, memory/file contents, compacted summaries, raw provider response bodies, or raw `serde_json` error text (it quotes the offending input value). Log metadata instead — ids, counts, byte sizes, status codes, or `utils::json_error_location` for parse failures. A log line carrying user or model text is a privacy violation even at `debug`/`trace`. The only intentional credential exceptions are the operator-handoff setup token and the existing password-reset token while email delivery is unavailable; never log any other secret or user content.

## rules frotend (/frontend)

- studio canvas tools live in the canvas toolbar as the select/pan pair — select is the normal tool whenever the pan hand is off; no separate preview-bar toggle for picking elements.
- helper and settings copy should read plain and direct, like 2002-era software: avoid stacked short sentences, rhetorical ellipses ("X does"), cute verbs ("flips to"), and starting with a negative then an exception ("No key is needed unless…") — state the requirement directly and explain the behavior in complete sentences.
- privacy-affecting chat properties are chosen at creation time and cannot be changed afterwards; a toggle that can be accidentally unmarked would silently leak the chat again.

## rules migrations (/migrations)

- group schema changes by domain into create-table migrations; don't add a one-line migration per column
- `migrate()` stores the migration count in `PRAGMA user_version`; never renumber or rewrite a migration a store already applied
