# Volt

Le volume de chaque appli, à la molette du clavier (Razer BlackWidow V3) : Windows, jeux, musique et Discord. Petit programme Windows en Rust, sans console, avec une surimpression à l'écran et une fenêtre de réglage compacte, au choix table de mixage (une tranche par piste) ou molette (la piste choisie en grand cadran), les applis à ajouter en un clic (celles qui jouent du son et celles qui sont simplement ouvertes) et un interrupteur casque ou haut-parleurs.

## Commandes

| Sur le clavier | Action |
|---|---|
| Molette | Volume de la piste choisie |
| Bouton multimédia, 1 appui | Piste suivante : Général, Jeux, Musique, Discord |
| Bouton multimédia, 2 appuis | Sortie suivante : casque ou haut-parleurs |
| Bouton multimédia, 3 appuis | Ouvrir la fenêtre de réglage |
| Ctrl + Alt + 1 à 4 | Choisir une piste |
| Ctrl + Alt + 5 | Sortie suivante |

Tant que Volt tourne, ces touches ne font plus leur action habituelle dans Windows. Le bouton « Quitter le programme » de la fenêtre de réglage rend tout normal.

## Installation

Dans PowerShell :

```powershell
irm https://raw.githubusercontent.com/XebecheWasHere/volt/main/install.ps1 | iex
```

Volt est installé dans `%LOCALAPPDATA%\Programs\Volt`, avec des raccourcis sur le Bureau et dans le menu Démarrer, et se lance avec Windows. Les réglages sont dans `config.json`, à côté de `volt.exe`.

Dans la fenêtre, l'icône de réglages ouvre une page avec : les périphériques du casque et des haut-parleurs, la sortie de chaque piste (par exemple la musique sur les haut-parleurs et Discord dans le casque), le pas de la molette (1, 2 ou 5 %), la durée et la position de la surimpression, la présentation des pistes (table de mixage ou molette), le thème, le lancement avec Windows et le rappel des raccourcis.

## Mises à jour

Volt vérifie les nouvelles versions au démarrage puis toutes les 6 heures. Quand une version est disponible, la fenêtre de réglage affiche un bouton « Mettre à jour » : Volt télécharge la nouvelle version, vérifie son empreinte SHA-256 auprès de GitHub, se remplace et redémarre. Un fichier dont l'empreinte ne correspond pas est refusé.

Pour publier une version : changer `version` dans `Cargo.toml` et pousser sur `main`. GitHub lance les tests, compile `volt.exe` et, si cette version n'a pas encore de release, la crée avec son tag `vX.Y.Z`.

## Compiler soi-même

```powershell
rustup default stable-x86_64-pc-windows-msvc
cargo test
cargo build --release
```

Le logo est dans `assets/` (SVG, PNG, ICO).

La fenêtre de réglage est dans `ui/` (HTML, CSS, JS sans framework), intégrée au .exe à la compilation. Avant de pousser :

```powershell
cargo fmt; cargo clippy --all-targets -- -D warnings
npm ci; npm run format; npm run check
```

GitHub refait ces vérifications (et les tests) à chaque envoi ; une version qui échoue n'est pas publiée.
