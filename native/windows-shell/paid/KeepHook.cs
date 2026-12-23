using System; using System.IO;
// The hook of a recording: keeps one hook's input, byte for byte, in a file named after the moment
// it started. Says nothing, so the agent goes on as if there were no hook.
public static class KeepHook {
  public static void Main() {
    long at = (DateTime.UtcNow.Ticks - 621355968000000000L) / 10000; string to = Environment.GetEnvironmentVariable("AW_KEEP_HOOKS");
    if (string.IsNullOrEmpty(to)) return;
    string name = Path.Combine(to, at + "-" + System.Diagnostics.Process.GetCurrentProcess().Id);
    using (var file = File.Create(name + ".part")) Console.OpenStandardInput().CopyTo(file);
    File.Move(name + ".part", name + ".json");
  }
}
