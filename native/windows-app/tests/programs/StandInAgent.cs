using System; using System.Diagnostics; using System.IO; using System.Linq; using System.Text.RegularExpressions; using System.Threading;
// In place of claude.exe and codex.exe in the test of the paid checks' runner: it calls the hooks
// it was given, writes a transcript, asks for permission and waits for Escape. Starts no model.
public static class StandInAgent {
  static string hook; static string transcript;
  static void Hook(string name, string tool = null) {
    var start = new ProcessStartInfo(hook) { UseShellExecute = false, RedirectStandardInput = true, CreateNoWindow = true };
    using (var keeper = Process.Start(start)) {
      keeper.StandardInput.Write("{\"session_id\":\"s1\",\"transcript_path\":\"" + transcript.Replace("\\", "\\\\") + "\",\"hook_event_name\":\"" + name + "\"" + (tool == null ? "" : ",\"tool_name\":\"" + tool + "\"") + "}");
      keeper.StandardInput.Close(); keeper.WaitForExit(); } }
  static void Line(string type) {
    using (var file = new StreamWriter(new FileStream(transcript, FileMode.Append, FileAccess.Write, FileShare.ReadWrite))) file.Write("{\"type\":\"" + type + "\"}\n"); }
  public static int Main(string[] words) {
    var me = Process.GetCurrentProcess(); bool codex = me.ProcessName == "codex";
    if (words.Contains("--version")) { Console.WriteLine(codex ? "codex-cli 9.9.9" : "9.9.9 (Claude Code)"); return 0; }
    string folder = Environment.GetEnvironmentVariable(codex ? "CODEX_HOME" : "CLAUDE_CONFIG_DIR");
    string settings = codex ? Path.Combine(folder, "hooks.json") : words[Array.IndexOf(words, "--settings") + 1];
    hook = Regex.Match(File.ReadAllText(settings), "[A-Z]:/[^\"']+?keep-hook\\.exe").Value;
    transcript = Path.Combine(folder, "transcript-" + me.Id + ".jsonl");
    Hook("SessionStart"); Line("user"); Hook("UserPromptSubmit"); Hook("PreToolUse", "Bash"); Line("assistant");
    if (words.Contains("-p") || words.Contains("exec")) { Hook("Stop"); return 0; }
    // Claude is closed from outside; Codex is asked to leave.
    string typed = "";
    while (true) {
      var key = Console.ReadKey(true);
      if (key.Key == ConsoleKey.Escape) { Line("interrupted"); if (!codex) { Thread.Sleep(300); return 0; } }
      else if (key.Key == ConsoleKey.Enter) { if (typed == "/quit") { Line("left"); return 0; } typed = ""; }
      else typed += key.KeyChar; } }
}
