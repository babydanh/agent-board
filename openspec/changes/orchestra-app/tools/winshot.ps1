param([int]$id,[string]$file)
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;using System.Runtime.InteropServices;
public class W{[DllImport("user32.dll")]public static extern bool PrintWindow(IntPtr h,IntPtr d,uint f);[DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out R r);[DllImport("user32.dll")]public static extern bool SetProcessDPIAware();public struct R{public int L,T,Rr,B;}}
"@
[void][W]::SetProcessDPIAware();$h=(Get-Process -Id $id).MainWindowHandle;if($h -eq 0){'no window';exit}
$r=New-Object W+R;[void][W]::GetWindowRect($h,[ref]$r);$b=New-Object Drawing.Bitmap ($r.Rr-$r.L),($r.B-$r.T);$g=[Drawing.Graphics]::FromImage($b);$d=$g.GetHdc();[void][W]::PrintWindow($h,$d,2);$g.ReleaseHdc($d);$b.Save($file);"window $($b.Width)x$($b.Height)"
