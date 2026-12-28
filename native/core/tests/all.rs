//! Every test of the core, in one program: a hundred programs took longer to link and to start
//! than to run. A new file under `tests/` is named here, and a file that is not fails the case
//! below. The cases of one file run with `cargo test --test all <file>::`.

mod agent_folders;
mod agent_install;
mod agent_process_rules;
mod agent_program;
mod agents_heard;
mod background_row;
mod background_session;
mod byte_count;
mod capture;
mod catalog_fixture;
mod changelog;
mod claude_record;
mod claude_record_recognition;
mod claude_status;
mod claude_usage;
mod closed_terminal;
mod codex_clients;
mod codex_questions;
mod codex_quota_fixture;
mod codex_recovery;
mod codex_trust;
mod desktop_link_fixture;
mod desktop_session_link;
mod dialog_on_screen;
mod discovered_process;
mod elicitation;
mod end_agent_question;
mod event;
mod event_engine;
mod event_log;
mod event_log_fixture;
mod fork;
mod freshness;
mod geometry;
mod git_hook_profile;
mod git_hook_windows;
mod git_preview;
mod git_rules;
mod headless_runs;
mod history;
mod history_store;
mod json_object;
mod lifecycle;
mod listed_folders;
mod live_sessions;
mod memory_files;
mod menu;
mod menu_fixture;
mod menu_icon;
mod mode_transition;
mod ordering;
mod presence;
mod read_schedule;
mod record_watch;
mod reducer;
mod release_version;
mod remembered_wait;
mod request;
mod resource_attribution;
mod resource_figures;
mod resource_history;
mod resource_monitor;
mod resources_page;
mod row_age;
mod search_fixture;
mod session;
mod session_click;
mod session_description;
mod session_focus;
mod session_reach;
mod settings_file;
mod settings_fixtures;
mod settings_pages;
mod settings_window;
mod settings_words;
mod subagent_dialogs;
mod supervisor_log;
mod supervisor_log_fixture;
mod support;
mod theme;
mod theme_editor;
mod theme_fixture;
mod theme_store;
mod tooling_page;
mod transcript_facts;
mod transcript_locator;
mod transcript_provenance;
mod transcript_reader;
mod transcript_watch;
mod transcript_watcher;
mod usage_limits;
mod usage_profiles;
mod virtual_key_shortcut;
mod waiting_beacon;
mod waiting_chats;
mod waiting_chats_fixture;
mod widget_card;
mod widget_fit;
mod widget_frame;
mod widget_list;
mod widget_resources;
mod widget_row;
mod widget_row_parts;
mod widget_settings;
mod widget_text;
mod widget_text_fixture;
mod windows_process_reading;
mod wire;
mod working_copies;
mod working_copies_page;

/// Cargo runs only what this file names (`autotests = false`), so a forgotten file would pass
/// by never running.
#[test]
fn every_test_file_is_named_here() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let mut on_disk: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .map(|name| name.trim_end_matches(".rs").to_owned())
        .filter(|name| name != "all" && !name.starts_with('.'))
        .collect();
    on_disk.sort();
    let named: Vec<&str> = include_str!("all.rs")
        .lines()
        .filter_map(|line| line.strip_prefix("mod ")?.strip_suffix(';'))
        .collect();
    assert_eq!(named, on_disk);
}
