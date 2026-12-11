# Installe (ou réinstalle) Volt dans %LOCALAPPDATA%\Programs\Volt, crée les raccourcis et le lance.
# Usage : irm https://raw.githubusercontent.com/XebecheWasHere/volt/main/install.ps1 | iex
$ErrorActionPreference = 'Stop'
$dir = Join-Path $env:LOCALAPPDATA 'Programs\Volt'
$exe = Join-Path $dir 'volt.exe'
New-Item -ItemType Directory -Force $dir | Out-Null

Get-Process volt -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 500

Write-Host 'Téléchargement de la dernière version de Volt...'
Invoke-WebRequest -UseBasicParsing 'https://github.com/XebecheWasHere/volt/releases/latest/download/volt.exe' -OutFile $exe

$sh = New-Object -ComObject WScript.Shell
$liens = @(
  @{ Dossier = [Environment]::GetFolderPath('Desktop');  Args = '' },
  @{ Dossier = [Environment]::GetFolderPath('Programs'); Args = '' }
)
foreach ($l in $liens) {
  $s = $sh.CreateShortcut((Join-Path $l.Dossier 'Volt.lnk'))
  $s.TargetPath = $exe
  $s.Arguments = $l.Args
  $s.WorkingDirectory = $dir
  $s.IconLocation = "$exe,0"
  $s.Save()
}

# Lancement avec Windows (réglable ensuite dans Volt) ; l'ancien raccourci du dossier Démarrage n'est plus utilisé.
Remove-Item (Join-Path ([Environment]::GetFolderPath('Startup')) 'Volt.lnk') -ErrorAction SilentlyContinue
Set-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name 'Volt' -Value ('"' + $exe + '" --background')

Start-Process $exe
Write-Host "Volt est installé dans $dir (raccourcis : Bureau et menu Démarrer ; lancement avec Windows activé)."
