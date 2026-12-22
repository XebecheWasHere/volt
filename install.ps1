# Installe (ou réinstalle) Volt dans %LOCALAPPDATA%\Programs\Volt, crée les raccourcis et le lance.
# Usage : irm https://raw.githubusercontent.com/XebecheWasHere/volt/main/install.ps1 | iex
$ErrorActionPreference = 'Stop'
$dir = Join-Path $env:LOCALAPPDATA 'Programs\Volt'
$exe = Join-Path $dir 'volt.exe'
New-Item -ItemType Directory -Force $dir | Out-Null

Write-Host 'Téléchargement de la dernière version de Volt...'
$rel = Invoke-RestMethod -UseBasicParsing -Headers @{ 'User-Agent' = 'volt' } 'https://api.github.com/repos/XebecheWasHere/volt/releases/latest'
$asset = $rel.assets | Where-Object { $_.name -eq 'volt.exe' } | Select-Object -First 1
if (-not $asset -or -not $asset.digest) { throw 'Version publiée introuvable ou sans empreinte SHA-256 : installation annulée.' }
$new = Join-Path $dir 'volt.new.exe'
Invoke-WebRequest -UseBasicParsing $asset.browser_download_url -OutFile $new
# Le fichier n'est installé que si son empreinte est celle que GitHub annonce pour la release.
$attendu = ($asset.digest -replace '^sha256:', '').ToLower()
$obtenu = (Get-FileHash -Algorithm SHA256 $new).Hash.ToLower()
if ($obtenu -ne $attendu) { Remove-Item $new; throw 'Fichier téléchargé refusé : son empreinte ne correspond pas à la version publiée.' }

Get-Process volt -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 500
Move-Item -Force $new $exe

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
