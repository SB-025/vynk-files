# Tells the program's oldest window that the left button was let go x to the right of its corner and y above it.
param([int]$id, [int]$x, [int]$y)
Add-Type @'
using System; using System.Runtime.InteropServices;
public class W {
  public delegate bool F(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(F f, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out int p);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  public static void Up(int id, int x, int y) {
    // the driver's window is the one it was told to look at: every window hears it, only the dragging one minds
    EnumWindows((h, l) => { int p; GetWindowThreadProcessId(h, out p); if (p == id && IsWindowVisible(h)) PostMessage(h, 0x202, IntPtr.Zero, (IntPtr)((-y << 16) | (x & 0xffff))); return true; }, IntPtr.Zero);
  }
}
'@
[W]::Up($id, $x, $y)
