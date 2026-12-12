# Plume

Navigateur ultra-léger en Rust (tao + wry), qui s'appuie sur le moteur web du système
(WebKit sur macOS et Linux, WebView2 sur Windows).

## Configuration

Plume se règle avec un fichier texte, `config.txt`, à la manière de Ghostty :

- macOS : `~/Library/Application Support/Plume/config.txt`
- Windows : `%APPDATA%\Plume\config.txt`
- Linux : `~/.config/plume/config.txt`

Une option par ligne, `clé = valeur` ; les lignes qui commencent par `#` sont ignorées. Les clés
s'écrivent en kebab-case (les anciens noms, comme `unload_after`, restent lus). `keybind` se
répète, une ligne par raccourci. `plume --show-default-config` affiche toutes les clés avec leur
valeur par défaut et un commentaire.

La page **Plume › Réglages…** (⌘, ; Ctrl+, sous Windows et Linux) modifie le même fichier, en
gardant les commentaires et l'ordre des lignes. Elle a aussi deux boutons : « Ouvrir le fichier de
configuration » (éditeur par défaut du système) et « Recharger la configuration ».

**Rechargement à chaud** : ⇧⌘, (Ctrl+Shift+, ailleurs), ou automatiquement quand une fenêtre de
Plume revient au premier plan et que le fichier a changé. Une valeur invalide est signalée dans le
terminal et par un petit message dans la barre ; la valeur précédente est gardée.

### Apparence

| Clé | Valeurs | Défaut |
|---|---|---|
| `theme` | `system`, `light`, `dark` | `system` |
| `background`, `foreground`, `accent` | couleur `#rrggbb` (ou `#rgb`) pour les deux thèmes ; vide = intégrée (accent : couleur du texte, atténuée, sans teinte) | vide |
| `light-background`, `light-foreground`, `light-accent` | couleur en thème clair (remplace la précédente) | vide |
| `dark-background`, `dark-foreground`, `dark-accent` | couleur en thème sombre | vide |
| `font-family` | police de la barre et des pages de Plume ; vide = système | vide |
| `font-size` | taille du texte des onglets, en px (9 à 20) | `12` |
| `bar-height` | hauteur de la barre, en px (32 à 64) | `40` |
| `tab-max-width` | largeur maximale d'un onglet, en px (80 à 600) ; `0` = pas de limite | `0` |
| `tab-align` | `left`, `center` | `left` |
| `tab-gap` | espace entre les onglets, en px (0 à 24) | `6` |
| `bar-padding` | marge gauche et droite des onglets et du champ d'adresse, en px (0 à 48) | `12` |
| `address-bar-padding` | marge intérieure du texte dans le champ d'adresse, en px (4 à 40) | `16` |
| `show-nav-buttons` | `true`, `false` : boutons précédent et suivant | `true` |
| `show-new-tab-button` | `true`, `false` : bouton « + » | `true` |
| `show-settings-button` | `true`, `false` : bouton réglages (engrenage) | `true` |
| `show-menu-button` | `true`, `false` : bouton menu (⋯) | `true` |
| `newtab-text` | texte au centre de la page nouvel onglet ; vide = rien | `Plume` |
| `suggestions-max` | nombre maximal de suggestions (1 à 20) | `8` |

### Navigation

| Clé | Valeurs | Défaut |
|---|---|---|
| `search` | `google`, `duckduckgo`, `brave`, `startpage`, `ecosia`, `custom` | `google` |
| `search-url` | avec `search = custom` : URL de recherche, `{q}` = texte cherché | vide |
| `show-bookmarks` | `true`, `false` : favoris sur la page vide quand le champ est vide | `true` |
| `homepage` | page des nouveaux onglets et fenêtres : `plume://newtab` ou une URL http(s) | `plume://newtab` |

### Confidentialité et performance

| Clé | Valeurs | Défaut |
|---|---|---|
| `history` | `true`, `false` (rien n'est enregistré) | `true` |
| `adblock` | `true`, `false` (macOS) | `true` |
| `private-accent` | teinte de la barre des fenêtres privées, `#rrggbb` | `#8a869c` |
| `private-shortcut-enabled` | `true`, `false` : raccourci de `new_private_window` | `true` |
| `unload-after` | minutes avant de décharger un onglet inactif ; `0` = jamais | `5` |

Les anciennes valeurs `on` et `off` restent acceptées.

### Raccourcis

`keybind = <touches>=<action>`, répétable. Modificateurs : `cmd` (ou `super`), `ctrl`, `alt` (ou
`opt`), `shift` ; touches : lettres, chiffres, `comma`, `period`, `equal`, `minus`, `[`, `]`,
`tab`, `left`, `right`, `up`, `down`, `f1` à `f12`… Le texte est coupé au dernier `=`, donc
`keybind = cmd+==zoom_in` marche. `keybind = <touches>=unbind` retire un raccourci par défaut,
`keybind = clear` les retire tous. Le premier raccourci d'une action s'affiche dans son menu, les
suivants dans le menu « Autres raccourcis ».

| Action | macOS | Windows, Linux |
|---|---|---|
| `new_tab` | `cmd+t` | `ctrl+t` |
| `close_tab` | `cmd+w` | `ctrl+w` |
| `focus_address_bar` | `cmd+l` | `ctrl+l` |
| `next_tab`, `previous_tab` | `cmd+shift+]`, `cmd+shift+[` | `ctrl+tab`, `ctrl+shift+tab` |
| `goto_tab_1` … `goto_tab_9` | `cmd+1` … `cmd+9` | `ctrl+1` … `ctrl+9` |
| `new_private_window` | `cmd+shift+n` | `ctrl+shift+n` |
| `open_settings` | `cmd+comma` | `ctrl+comma` |
| `reload_config` | `cmd+shift+comma` | `ctrl+shift+comma` |
| `toggle_adblock_site` | `cmd+shift+b` | `ctrl+shift+b` |
| `reload` | `cmd+r` | `ctrl+r` |
| `back`, `forward` | `cmd+[`, `cmd+]` | `ctrl+[`, `ctrl+]` |
| `zoom_in`, `zoom_out`, `zoom_reset` | `cmd+equal`, `cmd+minus`, `cmd+0` | `ctrl+equal`, `ctrl+minus`, `ctrl+0` |
| `open_menu` | aucun | aucun |
| `toggle_bookmark` | `cmd+d` | `ctrl+d` |
| `open_history` | `cmd+y` | `ctrl+h` |

## Précédent et suivant

Deux flèches à gauche de la barre (après les feux tricolores sur macOS) reculent et avancent dans
l'onglet actif, comme ⌘[ et ⌘]. Elles sont grisées quand c'est impossible, et sur un onglet
déchargé jusqu'à son rechargement. `show-nav-buttons = false` les masque.

## Favoris

Pas de barre de favoris : sur la page vide, quand le champ est vide, la liste des favoris
prend la place des suggestions, dans le même style (nom, puis domaine en gris). Dès qu'on
tape, les suggestions la remplacent ; en effaçant tout, elle revient. Sur un site, le champ
vide n'affiche rien.

- ↑/↓ et Entrée choisissent et ouvrent un favori ; clic : onglet actif ; ⌘clic ou clic
  molette : nouvel onglet.
- ⌘D (`toggle_bookmark`) ou « Ajouter aux favoris / Retirer des favoris » dans le menu ⋯ :
  ajoute ou retire la page actuelle. Le nom est le titre de la page raccourci (« Le Monde.fr
  – Actualités et infos » → « Le Monde »).
- Les favoris passent aussi dans les suggestions quand on tape, avant l'historique.
- Réglages : section Favoris pour renommer, retirer et réordonner (↑/↓).
- Stockage : `bookmarks.txt`, à côté de `config.txt`, une ligne `nom = url` par favori dans
  l'ordre d'affichage. Modifiable à la main, relu quand Plume revient au premier plan (ou
  avec ⇧⌘,).
- Fenêtre privée : les favoris s'affichent, mais ⌘D n'écrit rien.
- `show-bookmarks = false` masque la liste de la page vide.

## Menu ⋯

À droite de la barre, après le « + » : un bouton réglages (ouvre `plume://settings`) et un bouton
menu (⋯, ou l'action `open_menu`). Le menu s'affiche par-dessus la page comme l'îlot des
suggestions et se ferme avec Échap ou un clic à côté ; ↑/↓ et Entrée pour le parcourir au clavier.
Il propose : nouvel onglet, nouvelle fenêtre privée, zoom (− / 100 % / +), bloqueur sur ce site,
moteur de recherche, historique, thème (système, clair, sombre), réglages, ouvrir ou recharger le
fichier de configuration, et « À propos de Plume ». Chaque ligne affiche son raccourci actuel
(d'après les `keybind`). Les deux boutons se masquent avec `show-settings-button` et
`show-menu-button`.

## Navigation privée

**Fichier › Nouvelle fenêtre privée** (⇧⌘N, Ctrl+Shift+N ailleurs) ouvre une fenêtre dont la
barre est teintée (`private-accent`) et marquée d'une petite icône. Rien n'y est écrit sur le
disque : pas d'historique (les suggestions lisent l'historique existant sans rien y ajouter),
cookies, cache et stockage local gardés en mémoire et oubliés à la fermeture de la fenêtre. Sur
macOS, les onglets d'une même fenêtre privée partagent leur session, et chaque fenêtre privée a la
sienne ; sous Windows, les fenêtres privées partagent une session InPrivate. Le bloqueur reste
actif ; ⇧⌘B y ajoute une exception temporaire, sans toucher à `allowlist.txt`.

## Pages internes

Les pages `plume://` (nouvel onglet, réglages, historique) ne s'ouvrent que depuis Plume lui-même : barre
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
pages : les moins visitées et les plus anciennes sont retirées en premier.

### Page d'historique

`plume://history` (⌘Y, action `open_history`, ou « Historique » dans le menu ⋯ et le menu
Navigation) liste les pages par jour (Aujourd'hui, Hier, puis la date) : heure de la dernière
visite, titre, domaine. Clic : ouvre la page. Le champ du haut filtre en direct (titre et URL).

- Au survol d'une ligne : une croix la supprime ; « Oublier ce site » supprime toutes les pages
  du domaine (et de ses sous-domaines), après confirmation.
- Cases à cocher au survol (⇧clic pour une plage), puis « Supprimer la sélection ».
- « Effacer » : dernière heure, aujourd'hui, 7 derniers jours ou tout, après confirmation.

L'historique garde une ligne par page, avec sa dernière visite : effacer une période supprime les
pages visitées pendant cette période. Les suppressions sont écrites tout de suite dans
`history.txt`, et les suggestions ne proposent plus ces pages. Comme `plume://settings`, la page
n'accepte de messages que d'elle-même. En fenêtre privée, elle s'affiche, mais rien n'y est
ajouté.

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
