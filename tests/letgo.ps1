# With -front only puts the program's windows before all others and beside each other, as a window that is covered isn't drawn. Without:
# Tells the program's oldest window that the left button was let go x to the right of its corner and y above it.
param([int]$id, [int]$x, [int]$y, [switch]$front)
Add-Type @'
using System; using System.Runtime.InteropServices;
public class W {
  public delegate bool F(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(F f, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out int p);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int t, uint f);
  public static void Front(int id) {
    int n = 0;
    EnumWindows((h, l) => { int p; GetWindowThreadProcessId(h, out p); if (p == id && IsWindowVisible(h)) { SetWindowPos(h, (IntPtr)(-1), 20 + 80 * n, 20 + 50 * n, 0, 0, 0x11); n++; } return true; }, IntPtr.Zero);
  }
  public static void Up(int id, int x, int y) {
    // the driver's window is the one it was told to look at: every window hears it, only the dragging one minds
    EnumWindows((h, l) => { int p; GetWindowThreadProcessId(h, out p); if (p == id && IsWindowVisible(h)) PostMessage(h, 0x202, IntPtr.Zero, (IntPtr)((-y << 16) | (x & 0xffff))); return true; }, IntPtr.Zero);
  }
}
'@
if ($front) { [W]::Front($id) } else { [W]::Up($id, $x, $y) }
