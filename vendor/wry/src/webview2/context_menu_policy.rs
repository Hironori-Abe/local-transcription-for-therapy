// LoTT: native menu commands must not open online speech, search or sharing.
// Names are the unlocalized WebView2 command names, never selected user text.
pub(crate) fn is_local_edit_command(name: &str) -> bool {
  matches!(
    name,
    "undo" | "redo" | "cut" | "copy" | "paste" | "pasteAndMatchStyle" | "pasteAsPlainText" | "selectAll"
  )
}

#[cfg(test)]
mod tests {
  use super::is_local_edit_command;

  #[test]
  fn basic_editing_remains_available() {
    for name in ["undo", "redo", "cut", "copy", "paste", "pasteAndMatchStyle", "pasteAsPlainText", "selectAll"] {
      assert!(is_local_edit_command(name), "{name}");
    }
  }

  #[test]
  fn online_and_unknown_commands_are_excluded() {
    for name in ["voiceTyping", "dictation", "searchWeb", "share", "translate", "readAloud", "custom", "futureOnlineCommand", ""] {
      assert!(!is_local_edit_command(name), "{name}");
    }
  }
}
