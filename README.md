# Plume

Navigateur ultra-léger en Rust (tao + wry), qui s'appuie sur le moteur web du système
(WebKit sur macOS et Linux, WebView2 sur Windows).

## Configuration

Fichier `config.txt`, une option par ligne (`clé = valeur`, lignes `#` ignorées) :

- macOS : `~/Library/Application Support/Plume/config.txt`
- Windows : `%APPDATA%\Plume\config.txt`
- Linux : `~/.config/plume/config.txt`

| Option | Valeurs | Défaut |
|---|---|---|
| `search` | `google`, `duckduckgo`, `brave`, `startpage`, `ecosia` | `google` |
| `unload_after` | minutes avant déchargement d'un onglet inactif, `0` = jamais | `5` |
| `adblock` | `on`, `off` | `on` |

## Bloqueur de pubs et de traqueurs (macOS)

Plume utilise les *content blockers* natifs de WebKit (`WKContentRuleList`) : aucun
script n'est injecté dans les pages. Sur Windows et Linux, rien n'est bloqué pour l'instant.

- **Règles** : `src/adblock-rules.json`, compressé (DEFLATE) par `build.rs` et embarqué dans le
  binaire (~1 Mo au lieu de ~13 Mo). La liste est décompressée puis compilée par
  WebKit au premier lancement (quelques secondes), puis gardée en cache dans
  `~/Library/Application Support/Plume/ContentRuleLists`. Elle n'est recompilée que si le
  fichier change (empreinte calculée par `build.rs`).
- **Exceptions par site** : menu Fichier › « Désactiver le bloqueur sur ce site » (⇧⌘B).
  Les domaines sont enregistrés dans `allowlist.txt`, à côté de `config.txt` (un domaine
  par ligne, lignes `#` ignorées). `example.com` couvre aussi ses sous-domaines.

### Source et licence des règles

Les règles sont converties depuis [EasyList](https://easylist.to/easylist/easylist.txt) et
[EasyPrivacy](https://easylist.to/easylist/easyprivacy.txt), © les auteurs d'EasyList,
publiées sous double licence GPLv3 (ou ultérieure) et Creative Commons
Attribution-ShareAlike 3.0 (ou ultérieure) : <https://easylist.to/pages/licence.html>.
`src/adblock-rules.json` est une adaptation de ces listes et reste soumis à ces licences.

Seuls les filtres réseau sont convertis. Le masquage d'éléments (`##`) et les filtres
sans équivalent WebKit (`$redirect`, `$csp`, `$popup`, expressions `/regex/`…) sont ignorés.

### Mettre à jour la liste

```sh
python3 scripts/update-adblock.py        # télécharge EasyList + EasyPrivacy et régénère le JSON
swift scripts/check-adblock.swift        # vérifie que WebKit compile la liste (macOS)
cargo build --release
```

Le script refuse d'écrire une liste de plus de 150 000 règles (limite de WebKit par liste).
