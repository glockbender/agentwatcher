using System; using System.Collections; using System.Collections.Generic; using System.IO; using System.Linq; using System.Text; using System.Text.RegularExpressions; using System.Web.Script.Serialization;
// Turns a raw recording into one that may be published: only the fields Agent Watch reads stay,
// every text, path and title is replaced, and identifiers are renamed the same way everywhere.
public static class Scrub {
  static readonly JavaScriptSerializer Json = new JavaScriptSerializer { MaxJsonLength = int.MaxValue, RecursionLimit = 200 };
  static Dictionary<string, string> names = new Dictionary<string, string>(); static bool codex; static Dictionary<string, int> counts = new Dictionary<string, int>();
  static string Id(string raw, string kind) {
    if (string.IsNullOrEmpty(raw)) return raw; string known; if (names.TryGetValue(raw, out known)) return known;
    if (raw.StartsWith("toolu_")) kind = "toolu"; else if (raw.StartsWith("call_")) kind = "call"; else if (raw.StartsWith("msg_")) kind = "msg";
    int n; counts.TryGetValue(kind, out n); if (kind == "session") { counts[kind] = ++n; return names[raw] = "00000000-0000-4000-8000-" + n.ToString("D12"); } counts[kind] = ++n; return names[raw] = kind + (kind == "toolu" || kind == "call" || kind == "msg" ? "_" : "-") + n; }
  static readonly HashSet<string> Words = new HashSet<string> { "type", "subtype", "timestamp", "role", "model", "promptSource", "rowSource", "kind", "delivery", "status", "thread_source", "stop_reason", "hook_event_name", "source", "permission_mode", "tool_name", "agent_type", "reason", "waitingFor", "name", "codex_error_info", "level" };
  static readonly Dictionary<string, string> Ids = new Dictionary<string, string> { { "id", "id" }, { "tool_use_id", "toolu" }, { "agentId", "agent" }, { "agent_id", "agent" }, { "resumedAgentId", "agent" }, { "interruptedMessageId", "msg" }, { "call_id", "call" }, { "sessionId", "session" }, { "session_id", "session" } };
  static readonly HashSet<string> Texts = new HashSet<string> { "text", "content", "prompt", "title", "aiTitle", "customTitle", "error" };
  static readonly HashSet<string> Parts = new HashSet<string> { "message", "content", "attachment", "origin", "toolUseResult", "usage", "payload", "item", "info", "error", "last_token_usage", "questions", "background_tasks", "effort", "tool_input" };
  static readonly HashSet<string> Flags = new HashSet<string> { "isSidechain", "is_error", "isAsync", "stop_hook_active", "run_in_background", "is_interrupt", "statusUpdatedAt", "updatedAt", "model_context_window" };
  static string Element(string text, string name) { var m = Regex.Match(text, "<" + name + ">([^<]*)</" + name + ">"); return m.Success ? m.Groups[1].Value : null; }
  static string Text(string s) {
    if (s == "[Request interrupted by user]" || s == "[Request interrupted by user for tool use]") return s;
    if (s.StartsWith("<task-notification>")) { var b = new StringBuilder("<task-notification>\n");
      foreach (var n in new[] { "task-id", "tool-use-id", "status" }) { var v = Element(s, n); if (v != null) b.Append("<" + n + ">" + (n == "status" ? v : Id(v, "task")) + "</" + n + ">\n"); }
      return b.Append("</task-notification>").ToString(); }
    return s.Length == 0 ? "" : "text"; }
  static object Walk(object value, string key) {
    var map = value as Dictionary<string, object>; if (map != null) { var kept = new Dictionary<string, object>();
      foreach (var pair in map) { string k = pair.Key; object v = pair.Value; var s = v as string;
        if (k == "transcript_path") kept[k] = "/agent/transcript.jsonl"; else if (k == "cwd") kept[k] = "/work/project"; else if (k == "pid") kept[k] = 4242;
        else if (s != null && Ids.ContainsKey(k)) kept[k] = Id(s, codex && Ids[k] == "agent" ? "session" : Ids[k]);
        else if (s != null && Words.Contains(k)) { if (Regex.IsMatch(s, @"^[A-Za-z0-9_.:\- ]{1,60}$")) kept[k] = s; }
        else if (s != null && Texts.Contains(k)) kept[k] = Text(s);
        else if (Flags.Contains(k) && !(v is IEnumerable && !(v is string))) kept[k] = v;
        else if (key == "usage" || key == "last_token_usage") { if (v is int || v is long || v is decimal) kept[k] = v; }
        else if (Parts.Contains(k) && v != null && s == null) kept[k] = Walk(v, k); else if (Parts.Contains(k) && s != null) kept[k] = Text(s); }
      return kept; }
    var list = value as IEnumerable; if (list != null && !(value is string)) { var all = new List<object>(); foreach (var one in list) all.Add(one is string ? (object)Text((string)one) : Walk(one, key)); return all; }
    return value; }
  public static void File(string from, string to, string note) {
    names.Clear(); counts.Clear(); codex = note != null && note.Contains("\"agent\":\"codex\""); var lines = new List<string>(); if (note != null) lines.Add(note);
    // Every hook names its agents before the transcript does, so that a subagent is `agent-1` in both.
    var all = System.IO.File.ReadAllLines(from).Select(l => (Dictionary<string, object>)Json.DeserializeObject(l)).OrderBy(l => Convert.ToInt64(l["at"])).ToList();
    foreach (var one in all) if (one.ContainsKey("hook")) Walk(one["hook"], "hook");
    foreach (var one in all) { var kept = new Dictionary<string, object> { { "at", one["at"] } }; foreach (var k in new[] { "hook", "line", "record" }) if (one.ContainsKey(k)) kept[k] = Walk(one[k], k); if (one.ContainsKey("thread")) kept["thread"] = Id((string)one["thread"], "session"); if (one.ContainsKey("person")) kept["person"] = one["person"]; lines.Add(Json.Serialize(kept).Replace("\\u003c", "<").Replace("\\u003e", ">")); }
    System.IO.File.WriteAllText(to, string.Join("\n", lines) + "\n", new UTF8Encoding(false)); }
}
