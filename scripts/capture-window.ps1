<#
.SYNOPSIS
    Abre el launcher, envía teclas y guarda una captura SOLO de su ventana.

.DESCRIPTION
    Pensado para verificar cambios de interfaz (también por un agente de IA,
    que puede leer el PNG resultante). Desactiva el mando para que la entrada
    sea solo la del script, y cierra la app al terminar.

    Teclas en formato SendKeys: {RIGHT} {LEFT} {UP} {DOWN} {ENTER} {ESC}
    {BACKSPACE} {DELETE}.

.EXAMPLE
    .\scripts\capture-window.ps1 -Out C:\Temp\inicio.png
.EXAMPLE
    # SNES (2 a la derecha), entrar y elegir el segundo juego.
    .\scripts\capture-window.ps1 -Out C:\Temp\snes.png -Keys "{RIGHT}","{RIGHT}","{ENTER}","{RIGHT}"
#>
param(
    [Parameter(Mandatory)] [string]$Out,
    [string[]]$Keys = @(),
    [int]$Wait = 5,
    [string]$Exe = "",
    [string]$ExeArgs = ""
)

$ErrorActionPreference = "Stop"
# En PowerShell 5.1, $PSScriptRoot aún no existe en los valores por defecto de param.
if (-not $Exe) { $Exe = Join-Path (Split-Path -Parent $PSScriptRoot) "target\debug\titanyx.exe" }
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type @"
using System; using System.Runtime.InteropServices;
public static class TitanyxCapture {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
}
"@
[TitanyxCapture]::SetProcessDPIAware() | Out-Null

$env:TITANYX_NO_GAMEPAD = "1"
$process = if ($ExeArgs) { Start-Process -FilePath $Exe -ArgumentList $ExeArgs -PassThru } else { Start-Process -FilePath $Exe -PassThru }
try {
    Start-Sleep -Seconds $Wait
    $process.Refresh()
    if ($process.HasExited) { throw "La app se cerró al arrancar (código $($process.ExitCode)). Ejecútala desde una terminal para ver el error." }
    $handle = $process.MainWindowHandle
    [TitanyxCapture]::SetForegroundWindow($handle) | Out-Null
    Start-Sleep -Milliseconds 400
    foreach ($key in $Keys) {
        [System.Windows.Forms.SendKeys]::SendWait($key)
        Start-Sleep -Milliseconds 700
    }
    Start-Sleep -Milliseconds 500

    $rect = New-Object TitanyxCapture+RECT
    [TitanyxCapture]::GetWindowRect($handle, [ref]$rect) | Out-Null
    $bitmap = New-Object System.Drawing.Bitmap ($rect.R - $rect.L), ($rect.B - $rect.T)
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    $graphics.CopyFromScreen($rect.L, $rect.T, 0, 0, $bitmap.Size)
    $bitmap.Save($Out, [System.Drawing.Imaging.ImageFormat]::Png)
    Write-Host "captura $($bitmap.Width)x$($bitmap.Height) -> $Out"
} finally {
    if (-not $process.HasExited) { Stop-Process -Id $process.Id -Confirm:$false }
    Remove-Item Env:\TITANYX_NO_GAMEPAD -ErrorAction SilentlyContinue
}
