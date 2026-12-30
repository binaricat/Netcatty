use super::*;
use crate::chrome::overlays::toast_warning;
use crate::chrome::side_panel::state::AiPermissionMode;
use crate::chrome::vault::snippets::{
    PendingSnippetImport, SnippetDeleteTarget, SnippetImportConflictAction, SnippetsAction,
    build_snippet_export_payload, build_snippet_import_samples_zip,
    combine_snippet_import_payloads, extract_template_vars, merge_snippet_import_payload,
    parse_snippet_import_payload, sanitize_transfer_file_name_part,
};
use netcatty_domain::models::{MultiLineRunMode, Snippet, SnippetKind as SavedKind};
use netcatty_domain::snippet_parameters::Template;
use netcatty_terminal::{SessionStatus as LiveStatus, WorkspaceViewMode};
use std::io::Write as _;
use std::time::Duration;


#[cfg(all(test, feature = "ui-tests"))]
mod ssh_tests;
#[cfg(all(test, feature = "ui-tests"))]
mod telnet_tests;
mod execution;
mod library;
mod dispatch;
mod draft;
#[allow(unused_imports)]
use self::dispatch::*;

#[cfg(test)]
#[path = "vault_snippet_run_tests.rs"]
mod vault_snippet_run_tests;

#[cfg(all(test, feature = "ui-tests", target_os = "macos"))]
mod capture_tests;

#[cfg(all(test, feature = "ui-tests"))]
mod draft_tests;
