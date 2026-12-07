//! `[session] resume_command_leading_space`: what a restart resume types into a pane's shell. A fake "shell" that records its
//! input shows the exact bytes; the real shell's history is checked end to end in `tests/resume_leading_space.rs`.

use super::close_when_resumed_agent_exits_tests::{
    pane_waiting_to_resume, recording_shell, remove_scratch, scratch_dir, shut_down_runtimes,
    test_app, wait_for_lines, AGENT_ARGV, AGENT_COMMAND,
};

/// What typing a resume of `AGENT_ARGV` into a shell named `bash` records, for a given pair of settings.
async fn typed_with(close_pane: bool, leading_space: bool) -> String {
    let dir = scratch_dir("leading-space");
    let (shell, typed) = recording_shell(&dir, "bash");
    let mut app = test_app();
    app.state.default_shell = shell.display().to_string();
    app.state.close_pane_when_resumed_agent_exits = close_pane;
    app.state.resume_command_leading_space = leading_space;
    let (_pane_id, terminal_id) = pane_waiting_to_resume(
        &mut app,
        &dir,
        AGENT_ARGV.iter().map(|part| part.to_string()).collect(),
    );
    assert!(app.start_pending_agent_resume_for_terminal(&terminal_id, 24, 80, true));
    let text = wait_for_lines(&typed, 1).await;
    shut_down_runtimes(&mut app);
    remove_scratch(&dir);
    text
}

/// With the setting off the command is typed exactly as upstream types it (nothing is added, whatever the exit setting says).
/// With it on, exactly one space comes first and the rest is unchanged: a shell that leaves space-led lines out of its history
/// then does not record the line. With the exit setting on too, the space is before the command and the exit text after it.
#[tokio::test]
async fn the_resume_command_starts_with_one_space_only_when_the_setting_is_on() {
    assert_eq!(typed_with(false, false).await, format!("{AGENT_COMMAND}\n"));
    assert_eq!(
        typed_with(true, false).await,
        format!("{AGENT_COMMAND} && exit\n")
    );
    assert_eq!(typed_with(false, true).await, format!(" {AGENT_COMMAND}\n"));
    assert_eq!(
        typed_with(true, true).await,
        format!(" {AGENT_COMMAND} && exit\n")
    );
}
