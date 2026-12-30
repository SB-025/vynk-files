# Closes the app's real window, as its X does. The app has other, unseen windows that a plain CloseMainWindow may pick.
param([int]$id)
Add-Type @'
using System; using System.Text; using System.Runtime.InteropServices;
public class W {
  public delegate bool F(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(F f, IntPtr l);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out int p);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  public static int Close(int id) {
    int n = 0;
    EnumWindows((h, l) => { int p; GetWindowThreadProcessId(h, out p); var s = new StringBuilder(99); GetClassName(h, s, 99);
      if (p == id && s.ToString() == "Tauri Window") { PostMessage(h, 0x10, IntPtr.Zero, IntPtr.Zero); n++; } return true; }, IntPtr.Zero);
    return n;
  }
}
'@
[W]::Close($id)
