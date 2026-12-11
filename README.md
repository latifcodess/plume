# Plume

Navigateur ultra-léger en Rust (tao + wry), qui s'appuie sur le moteur web du système
(WebKit sur macOS et Linux, WebView2 sur Windows).

## Configuration

Les réglages se changent dans **Plume › Réglages…** (⌘, ; Ctrl+, sous Windows et Linux), une page
locale `plume://settings` : chaque changement est enregistré tout de suite et s'applique sans
redémarrer. Ils restent modifiables à la main dans le fichier `config.txt`, une option par ligne
(`clé = valeur`, lignes `#` ignorées et conservées par la page de réglages) :

- macOS : `~/Library/Application Support/Plume/config.txt`
- Windows : `%APPDATA%\Plume\config.txt`
- Linux : `~/.config/plume/config.txt`

| Option | Valeurs | Défaut |
|---|---|---|
| `search` | `google`, `duckduckgo`, `brave`, `startpage`, `ecosia` | `google` |
| `unload_after` | minutes avant déchargement d'un onglet inactif, `0` = jamais | `5` |
| `adblock` | `on`, `off` | `on` |
| `history` | `on`, `off` (rien n'est enregistré) | `on` |

## Pages internes

Les pages `plume://` (nouvel onglet, réglages) ne s'ouvrent que depuis Plume lui-même : barre
d'adresse, menu, raccourcis, boutons, ou une autre page `plume://`. Un site web ne peut pas y
mener, ni par un lien, une redirection, `window.location`, un formulaire, `window.open` ou un
cadre : la navigation est refusée (et signalée dans le terminal). Les pages internes refusent
aussi d'être affichées dans un cadre. Les liens qui ouvrent une nouvelle fenêtre
(`target=_blank`, `window.open`) s'ouvrent dans un nouvel onglet.

## Historique et suggestions

Pendant la saisie, le champ complète en gris le domaine le plus visité qui commence par le texte
tapé (« lem » → « lemonde.fr ») : Tab ou → l'accepte, Entrée l'accepte et l'ouvre, Backspace le
retire. Pas de complétion pour une recherche (texte avec espace).

Les suggestions s'affichent dans la page vide d'un nouvel onglet, ou dans un îlot flottant sous la
barre quand un site est ouvert : rechercher le texte (ou aller à l'adresse tapée), les onglets
ouverts qui correspondent, puis l'historique classé par fréquence et récence.
↑/↓ pour choisir, Entrée pour ouvrir, Échap ou un clic sur la page pour fermer.

L'historique (pages http/https visitées, sans les pages de résultats des moteurs de recherche) est
un fichier texte, `history.txt`, dans le dossier de données de Plume
(`~/Library/Application Support/Plume`, `%APPDATA%\Plume` ou `~/.local/share/plume`). Il est
chargé au démarrage et réécrit au plus toutes les 30 s et à la fermeture. Il garde au plus 5 000
pages : les moins visitées et les plus anciennes sont retirées en premier. Pour l'effacer, supprimez
ce fichier quand Plume est fermé.

## Bloqueur de pubs et de traqueurs (macOS)

Plume utilise les *content blockers* natifs de WebKit (`WKContentRuleList`) : aucun
script n'est injecté dans les pages. Sur Windows et Linux, rien n'est bloqué pour l'instant.

- **Règles** : `src/adblock/*.json`, une liste par fichier (`network.json` pour le blocage
  des requêtes, `cosmetic.json` pour le masquage des emplacements de pub), chacune sous la
  limite WebKit de 150 000 règles. `build.rs` les compresse (DEFLATE) avant de les embarquer
  dans le binaire. Au premier lancement, elles sont décompressées puis compilées par WebKit
  (quelques secondes), puis gardées en cache dans
  `~/Library/Application Support/Plume/ContentRuleLists`. Chaque liste a sa propre empreinte
  et n'est recompilée que si son fichier change.
- **Exceptions par site** : menu Fichier › « Désactiver le bloqueur sur ce site » (⇧⌘B).
  Les domaines sont enregistrés dans `allowlist.txt`, à côté de `config.txt` (un domaine
  par ligne, lignes `#` ignorées). `example.com` couvre aussi ses sous-domaines.

### Source et licence des règles

Les règles sont converties depuis :

- [EasyList](https://easylist.to/easylist/easylist.txt) et
  [EasyPrivacy](https://easylist.to/easylist/easyprivacy.txt), © les auteurs d'EasyList,
  sous double licence GPLv3 (ou ultérieure) et Creative Commons Attribution-ShareAlike 3.0
  (ou ultérieure) : <https://easylist.to/pages/licence.html> ;
- [Liste FR](https://easylist-downloads.adblockplus.org/liste_fr.txt), liste complémentaire
  francophone d'EasyList (<https://github.com/easylist/listefr>), © ses auteurs, sous licence
  Creative Commons Attribution-ShareAlike 3.0 : <https://creativecommons.org/licenses/by-sa/3.0/>.

Les fichiers `src/adblock/*.json` sont une adaptation de ces listes et restent soumis à ces
licences.

Sont convertis les filtres réseau et le masquage d'éléments (`##`, `domaine##sélecteur`, avec
les exceptions `#@#` quand WebKit peut les exprimer). Sont ignorés : la syntaxe étendue
(`:-abp-has`, `:has-text`, `#?#`, `#$#`, `##+js`…) et les filtres sans équivalent WebKit
(`$redirect`, `$csp`, `$popup`, expressions `/regex/`…).

### Mettre à jour la liste

```sh
python3 scripts/update-adblock.py        # télécharge les listes et régénère src/adblock/*.json
swift scripts/check-adblock.swift        # vérifie que WebKit compile chaque liste (macOS)
cargo build --release
```

Au-delà de 150 000 règles (limite de WebKit par liste), le script découpe les règles réseau en
plusieurs fichiers (`network-2.json`…), en répétant les exceptions dans chacun.
