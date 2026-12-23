using System; using System.Runtime.InteropServices;
// Types into the console of a process a paid check started. No window is focused, so nothing else
// can receive the keys. The caller gives up its own console: run it in a process of its own.
public static class AgentConsole {
  [StructLayout(LayoutKind.Explicit, CharSet = CharSet.Unicode)] struct Input {
    [FieldOffset(0)] public ushort Type; [FieldOffset(4)] public int Down; [FieldOffset(8)] public ushort Repeat;
    [FieldOffset(10)] public ushort Key; [FieldOffset(12)] public ushort Scan; [FieldOffset(14)] public char Letter; [FieldOffset(16)] public uint State; }
  [DllImport("kernel32.dll")] static extern bool FreeConsole();
  [DllImport("kernel32.dll", SetLastError = true)] static extern bool AttachConsole(int pid);
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern IntPtr CreateFileW(string n, uint a, uint s, IntPtr p, uint d, uint f, IntPtr t);
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool WriteConsoleInputW(IntPtr h, Input[] r, int n, out int w);
  public static bool Type(int pid, string text) {
    FreeConsole(); if (!AttachConsole(pid)) return false;
    IntPtr input = CreateFileW("CONIN$", 0xC0000000, 3, IntPtr.Zero, 3, 0, IntPtr.Zero);
    foreach (char letter in text) {
      var keys = new Input[2];
      for (int i = 0; i < 2; i++) { keys[i].Type = 1; keys[i].Down = 1 - i; keys[i].Repeat = 1; keys[i].Letter = letter;
        keys[i].Key = letter == '\r' ? (ushort)13 : letter == '\x1b' ? (ushort)27 : (ushort)0; }
      int written; if (!WriteConsoleInputW(input, keys, 2, out written)) return false;
      System.Threading.Thread.Sleep(30);
    }
    return true; }
}
