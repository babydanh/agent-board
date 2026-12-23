# The app's real window through UI Automation, without the mouse: names what it shows, presses a button
# by its name, or takes a picture. The names are the ones a screen reader says.
# usage: window.ps1 <pid> names | press <name> | shot <file>
param([int]$id, [string]$do, [string]$what)
[Console]::OutputEncoding = [Text.Encoding]::UTF8
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Drawing
Add-Type @"
using System;using System.Runtime.InteropServices;
public class Win{
[DllImport("user32.dll")]public static extern bool PrintWindow(IntPtr h,IntPtr d,uint f);
[DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out R r);
[DllImport("user32.dll")]public static extern bool SetProcessDPIAware();
public struct R{public int L,T,Rr,B;}}
"@
[void][Win]::SetProcessDPIAware()
$handle = (Get-Process -Id $id).MainWindowHandle
if ($handle -eq 0) { 'no window'; exit 1 }
if ($do -eq 'shot') {
  $r = New-Object Win+R
  [void][Win]::GetWindowRect($handle, [ref]$r)
  $image = New-Object Drawing.Bitmap ($r.Rr - $r.L), ($r.B - $r.T)
  $graphics = [Drawing.Graphics]::FromImage($image)
  $dc = $graphics.GetHdc()
  [void][Win]::PrintWindow($handle, $dc, 2)
  $graphics.ReleaseHdc($dc)
  $image.Save($what)
  exit 0
}
$type = [Windows.Automation.AutomationElement]::ControlTypeProperty
$button = [Windows.Automation.ControlType]::Button
$find = New-Object Windows.Automation.PropertyCondition $type, $button
$all = [Windows.Automation.AutomationElement]::FromHandle($handle).FindAll('Descendants', $find)
if ($do -eq 'names') { $all | ForEach-Object { $_.Current.Name }; exit 0 }
$one = $all | Where-Object { $_.Current.Name -eq $what -or $_.Current.Name.StartsWith("$what,") } | Select-Object -First 1
if ($null -eq $one) { "no button $what"; exit 1 }
$pattern = $null
if ($one.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern, [ref]$pattern)) { $pattern.Invoke() }
elseif ($one.TryGetCurrentPattern([Windows.Automation.TogglePattern]::Pattern, [ref]$pattern)) { $pattern.Toggle() }
else { 'cannot be pressed'; exit 1 }
