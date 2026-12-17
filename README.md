# Plume

Navigateur ultra-léger en Rust (tao + wry), qui s'appuie sur le moteur web du système
(WebKit sur macOS et Linux, WebView2 sur Windows).

## Installation

Les fichiers sont sur la page [Releases](https://github.com/latifcodess/plume/releases).

**macOS** (11 ou plus récent, Apple Silicon et Intel) : ouvrir `Plume-<version>-macos.dmg` et
glisser Plume dans Applications. Plume n'est pas signé avec un certificat Apple Developer ni
notarisé : au premier lancement, macOS le bloque. Deux façons de l'autoriser :

- lancer Plume une première fois (macOS refuse), puis **Réglages Système › Confidentialité et
  sécurité**, en bas : « Ouvrir quand même », et confirmer ;
- ou, dans le Terminal : `xattr -dr com.apple.quarantine /Applications/Plume.app`

**Windows** (10 ou 11, x64) : dézipper `Plume-<version>-windows-x64.zip` et lancer `plume.exe`.
Plume a besoin de WebView2, déjà présent sur Windows 10 et 11. SmartScreen peut avertir au premier
lancement (exécutable non signé) : « Informations complémentaires › Exécuter quand même ».

**Linux** : bientôt.

## Configuration

Plume se règle avec un fichier texte, `config.txt`, à la manière de Ghostty :

- macOS : `~/Library/Application Support/Plume/config.txt`
- Windows : `%APPDATA%\Plume\config.txt`
- Linux : `~/.config/plume/config.txt`

Une option par ligne, `clé = valeur` ; les lignes qui commencent par `#` sont ignorées. Les clés
s'écrivent en kebab-case (les anciens noms, comme `unload_after`, restent lus). `keybind` se
répète, une ligne par raccourci. `plume --show-default-config` affiche toutes les clés avec leur
valeur par défaut et un commentaire, groupées par catégorie (dans le même ordre qu'ici). Toutes les
valeurs par défaut gardent l'apparence et le comportement habituels.

La page **Plume › Réglages…** (⌘, ; Ctrl+, sous Windows et Linux) modifie le même fichier, en
gardant les commentaires et l'ordre des lignes. Elle a aussi deux boutons : « Ouvrir le fichier de
configuration » (éditeur par défaut du système) et « Recharger la configuration ».

**Rechargement à chaud** : ⇧⌘, (Ctrl+Shift+, ailleurs), ou automatiquement quand une fenêtre de
Plume revient au premier plan et que `config.txt`, le thème utilisé ou le fichier `ui-css` a changé. Une valeur invalide est signalée dans le
terminal et par un petit message dans la barre ; la valeur précédente est gardée.

### Thèmes de couleurs

Comme dans Ghostty, un thème est un fichier de couleurs. `theme = <nom>` le choisit pour les deux
apparences, `theme = light:<nom1>,dark:<nom2>` en choisit un par apparence. `theme = system`,
`light` ou `dark` ne règle que l'apparence (comme `appearance`), sans thème de couleurs.

Thèmes intégrés : `plume` (les couleurs par défaut), `graphite` (gris froids), `sepia` (papier
chaud) et `ink` (noir et blanc francs). Pour en créer un, ajoutez un fichier dans le dossier
`themes/` à côté de `config.txt` (`themes/<nom>` ou `themes/<nom>.txt`) ; il l'emporte sur un
thème intégré du même nom. Un thème n'accepte que les clés de couleur et d'opacité ; les couleurs
de `config.txt` passent par-dessus. Un thème introuvable est signalé et le précédent est gardé.
Modifier le fichier du thème utilisé le recharge à chaud.

```
# themes/brume.txt
light-background = #eef1f4
light-foreground = #22303c
light-bar-background = #e6eaef
light-tab-indicator-color = #4b6478
dark-background = #161b21
dark-foreground = #d6dde4
dark-bar-background = #1b2128
dark-tab-indicator-color = #8aa3b8
suggestion-opacity = 0.8
```

### Thème et couleurs de base

| Clé | Description | Défaut |
|---|---|---|
| `theme` | Thème de couleurs : nom d'un thème (plume, graphite, sepia, ink, ou fichier du dossier themes/), ou light:nom1,dark:nom2. system, light ou dark : apparence seule (comme appearance). | `system` |
| `appearance` | Apparence : system (suit le système), light ou dark. | `system` |
| `background` | Couleur de fond (#rrggbb) des deux thèmes ; vide = celle du thème. | vide |
| `foreground` | Couleur du texte des deux thèmes ; vide = celle du thème. | vide |
| `accent` | Couleur d'accent (trait de l'onglet actif, ligne choisie) des deux thèmes ; vide = couleur du texte, atténuée. | vide |
| `light-background` | Fond en thème clair (remplace background) ; vide = #f0f0f2. | vide |
| `light-foreground` | Texte en thème clair ; vide = #1d1d1f. | vide |
| `light-accent` | Accent en thème clair ; vide = couleur du texte, atténuée. | vide |
| `dark-background` | Fond en thème sombre ; vide = #1e1e20. | vide |
| `dark-foreground` | Texte en thème sombre ; vide = #ececee. | vide |
| `dark-accent` | Accent en thème sombre ; vide = couleur du texte, atténuée. | vide |

### Couleurs des éléments

Chaque couleur (`#rrggbb` ou `#rgb`) existe aussi en `light-<clé>` et `dark-<clé>`, pour un seul
thème. Vide = dérivée des couleurs de base, comme aujourd'hui.

| Clé | Description | Défaut |
|---|---|---|
| `bar-background` | Fond de la barre ; vide = background. | vide |
| `bar-border-color` | Séparateur sous la barre et contours fins ; vide = intégré. | vide |
| `muted-color` | Texte atténué (domaines, raccourcis, icônes) ; vide = foreground à 50 %. | vide |
| `field-background` | Fond du champ d'adresse ; vide = intégré. | vide |
| `tab-active-color` | Texte de l'onglet actif ; vide = foreground. | vide |
| `tab-inactive-color` | Texte des onglets inactifs ; vide = foreground. | vide |
| `tab-unloaded-color` | Texte des onglets déchargés ; vide = foreground. | vide |
| `tab-indicator-color` | Trait sous l'onglet actif ; vide = accent. | vide |
| `selection-indicator-color` | Trait de la ligne choisie (suggestions, menu) ; vide = accent. | vide |
| `suggestion-color` | Texte des suggestions et des favoris ; vide = foreground. | vide |
| `suggestion-detail-color` | Texte en gris des suggestions (titre, domaine) ; vide = muted-color. | vide |
| `island-background` | Fond de l'îlot des suggestions (sur un site) ; vide = background. | vide |
| `island-border-color` | Contour de l'îlot et du menu ; vide = bar-border-color. | vide |
| `menu-background` | Fond du menu ⋯ ; vide = background. | vide |
| `menu-color` | Texte du menu ⋯ ; vide = foreground. | vide |
| `newtab-background` | Fond de la page vide ; vide = background. | vide |
| `newtab-color` | Texte au centre de la page vide ; vide = foreground. | vide |
| `pages-background` | Fond des pages Réglages et Historique ; vide = background. | vide |
| `pages-color` | Texte des pages Réglages et Historique ; vide = foreground. | vide |
| `notice-background` | Fond du message discret de la barre ; vide = intégré. | vide |
| `notice-color` | Texte du message discret ; vide = foreground. | vide |

### Opacités

| Clé | Description | Défaut |
|---|---|---|
| `tab-inactive-opacity` | Opacité du titre d'un onglet inactif (0 à 1). | `0.55` |
| `tab-hover-opacity` | Opacité du titre d'un onglet inactif survolé (0 à 1). | `0.8` |
| `tab-unloaded-opacity` | Opacité du titre d'un onglet déchargé (0 à 1). | `0.35` |
| `suggestion-opacity` | Opacité d'une suggestion ni survolée ni choisie (0 à 1). | `0.72` |
| `menu-item-opacity` | Opacité d'une ligne du menu ⋯ ni survolée ni choisie (0 à 1). | `0.78` |
| `button-opacity` | Opacité des icônes de la barre au repos (0 à 1). | `0.7` |
| `newtab-text-opacity` | Opacité du texte au centre de la page vide (0 à 1). | `0.16` |

### Police

| Clé | Description | Défaut |
|---|---|---|
| `font-family` | Police de la barre et des pages de Plume ; vide = celle du système. | vide |
| `font-size` | Taille du texte des onglets, en px (9 à 20). | `12` |
| `font-weight` | Graisse de la police de l'interface (100 à 900). | `400` |
| `letter-spacing` | Interlettrage de l'interface, en px (-2 à 4). | `0` |

### Barre

| Clé | Description | Défaut |
|---|---|---|
| `bar-height` | Hauteur de la barre, en px (32 à 64). | `40` |
| `bar-padding` | Marge gauche et droite des onglets et du champ d'adresse, en px (0 à 48). | `12` |
| `address-bar-padding` | Marge intérieure du texte dans le champ d'adresse, en px (4 à 40). | `16` |
| `show-nav-buttons` | Boutons précédent et suivant dans la barre (true ou false). | `true` |
| `show-new-tab-button` | Bouton « + » dans la barre (true ou false). | `true` |
| `show-settings-button` | Bouton réglages (engrenage) dans la barre (true ou false). | `true` |
| `show-menu-button` | Bouton menu (⋯) dans la barre (true ou false). | `true` |
| `bar-border` | Séparateur sous la barre (true ou false). | `true` |
| `icon-size` | Taille des icônes de la barre, en px (10 à 24). | `14` |
| `bar-middle-click` | Clic molette dans le vide de la barre : new-tab ou none. | `new-tab` |
| `bar-double-click` | Double-clic dans le vide de la barre : zoom (comme une barre de titre), new-tab ou none. | `zoom` |

### Onglets

| Clé | Description | Défaut |
|---|---|---|
| `tab-max-width` | Largeur maximale d'un onglet, en px (80 à 600) ; 0 = pas de limite. | `0` |
| `tab-align` | Onglets alignés à gauche (left) ou centrés (center). | `left` |
| `tab-gap` | Espace entre les onglets, en px (0 à 24). | `6` |
| `new-tab-position` | Nouvel onglet : à la fin (end) ou juste après l'onglet actif (after-current). | `end` |
| `close-tab-select` | Onglet affiché après fermeture de l'onglet actif : right, left ou last-used. | `right` |
| `last-tab-close` | Fermer le dernier onglet : keep (rien ne se passe), blank (onglet vide) ou close-window. | `keep` |
| `tab-indicator-width` | Largeur du trait sous l'onglet actif, en px (0 = aucun trait). | `18` |
| `tab-indicator-thickness` | Épaisseur du trait sous l'onglet actif, en px (1 à 6). | `2` |

### Formes

| Clé | Description | Défaut |
|---|---|---|
| `island-radius` | Rayon des coins de l'îlot des suggestions, en px (0 à 32). | `12` |
| `menu-radius` | Rayon des coins du menu ⋯, en px (0 à 32). | `12` |
| `island-width` | Largeur maximale de l'îlot des suggestions, en px (240 à 1600). | `720` |
| `shadow` | Ombre sous les îlots et le menu (true ou false). | `true` |
| `selection-indicator-thickness` | Épaisseur du trait de la ligne choisie, en px (1 à 6). | `2` |

### Animations

| Clé | Description | Défaut |
|---|---|---|
| `animations` | Animations et transitions de l'interface (true ou false). | `true` |
| `animation-duration` | Durée des transitions, en ms (0 à 2000). | `150` |

### Suggestions

| Clé | Description | Défaut |
|---|---|---|
| `suggestions` | Suggestions pendant la saisie (true ou false). | `true` |
| `suggestions-max` | Nombre maximal de suggestions sous la barre (1 à 20). | `8` |
| `suggestions-tabs` | Onglets ouverts au plus parmi les suggestions (0 à 20). | `3` |
| `suggestions-bookmarks` | Favoris au plus parmi les suggestions (0 à 20). | `3` |
| `suggestions-history` | Pages de l'historique au plus parmi les suggestions (0 à 20). | `20` |
| `suggestions-order` | Ordre des types, après « Rechercher » : tabs, bookmarks et history, séparés par des virgules. | `tabs,bookmarks,history` |
| `inline-completion` | Complétion en gris du domaine dans le champ (true ou false). | `true` |
| `suggestions-show-domain` | Adresse ou domaine dans les suggestions et les favoris (true ou false) ; false = noms et titres seuls. | `true` |

### Recherche

| Clé | Description | Défaut |
|---|---|---|
| `search` | Moteur : google, duckduckgo, brave, startpage, ecosia ou custom. | `google` |
| `search-url` | Avec search = custom : URL de recherche, {q} = texte cherché. | vide |

**Raccourcis de recherche** : `search-shortcut = <mot>=<URL avec {q}>`, répétable. Taper
« yt chat » cherche « chat » avec ce raccourci ; la ligne « Rechercher » des suggestions affiche le
site et le raccourci (« youtube.com (yt) »). Un mot seul, sans texte après, reste une recherche normale.

```
search-shortcut = yt=https://www.youtube.com/results?search_query={q}
search-shortcut = w=https://fr.wikipedia.org/w/index.php?search={q}
```

### Page vide

| Clé | Description | Défaut |
|---|---|---|
| `homepage` | Page des nouveaux onglets et fenêtres : plume://newtab ou une URL. | `plume://newtab` |
| `newtab-text` | Texte au centre de la page nouvel onglet ; vide = rien. | `Plume` |
| `show-bookmarks` | Favoris (bookmarks.txt) sur la page vide (true ou false). | `true` |
| `newtab-text-size` | Taille du texte au centre de la page vide, en px (8 à 96). | `12` |
| `bookmarks-align` | Liste des favoris : left (alignée sur le texte du champ) ou center. | `left` |

### Fenêtre

| Clé | Description | Défaut |
|---|---|---|
| `window-width` | Largeur d'une nouvelle fenêtre, en px (400 à 10000). | `1200` |
| `window-height` | Hauteur d'une nouvelle fenêtre, en px (300 à 10000). | `800` |
| `remember-window` | Rouvrir la fenêtre à la taille et à la position de la dernière fermeture (true ou false). | `false` |
| `default-zoom` | Zoom des pages, en % (30 à 300). | `100` |
| `remember-zoom` | Mémoriser le zoom choisi pour chaque site (true ou false). | `false` |

### Téléchargements

| Clé | Description | Défaut |
|---|---|---|
| `download-dir` | Dossier où enregistrer les téléchargements (chemin absolu ou ~/…) ; vide = dossier Téléchargements du système. | vide |
| `download-ask` | Demander où enregistrer chaque téléchargement, avec la boîte de dialogue du système (true ou false ; macOS et Windows). | `false` |

### Navigateur par défaut

| Clé | Description | Défaut |
|---|---|---|
| `check-default-browser` | Proposer au lancement de faire de Plume le navigateur par défaut, tant qu'il ne l'est pas, macOS (true ou false). | `true` |

### Mises à jour

| Clé | Description | Défaut |
|---|---|---|
| `auto-update` | Recherche au lancement, une fois par 24 h (macOS et Windows) : notify (message discret), download (téléchargée en arrière-plan, installée seulement sur votre demande) ou off. | `notify` |

### Confidentialité

| Clé | Description | Défaut |
|---|---|---|
| `history` | Enregistrer l'historique (true ou false). | `true` |
| `clear-history-on-exit` | Effacer l'historique en quittant Plume (true ou false). | `false` |
| `adblock` | Bloqueur de pubs et de traqueurs, macOS (true ou false). | `true` |
| `private-accent` | Teinte de la barre des fenêtres privées (#rrggbb). | `#8a869c` |
| `private-shortcut-enabled` | Raccourci de new_private_window actif (true ou false). | `true` |
| `user-agent` | User-agent envoyé aux sites (nouveaux onglets) ; vide = celui du système. | vide |

### Performance

| Clé | Description | Défaut |
|---|---|---|
| `unload-after` | Minutes avant de décharger un onglet inactif ; 0 = jamais. | `5` |

### CSS

| Clé | Description | Défaut |
|---|---|---|
| `ui-css` | Fichier CSS chargé après le style de Plume (barre, suggestions, menu, pages internes) ; chemin absolu ou relatif au dossier de config.txt. | vide |

Les anciennes valeurs `on` et `off` restent acceptées pour les clés true/false.

**CSS de l'interface** : `ui-css = <fichier>` charge une feuille de style après celle de Plume, comme `userChrome.css` :
dans la barre, les suggestions, les îlots, le menu ⋯ et les pages internes (page vide, Réglages,
Historique, Téléchargements, Mise à jour), jamais dans les sites. Chemin absolu, `~/…`, ou relatif au dossier de `config.txt` ;
512 Ko au plus. Le fichier est rechargé à chaud quand une fenêtre revient au premier plan.

Variables CSS (sur `:root`) : `--bg`, `--fg`, `--muted`, `--accent`, `--line`, `--field`, `--on`,
`--hover`, `--danger`, `--font`, `--font-size`, `--bar-h`, `--tab-gap`, `--bar-pad`, `--addr-pad`,
`--tab-max`, `--tab-justify`, `--private`, `--dur`, `--ease`, et celles des clés ci-dessus :
`--bar-bg`, `--bar-line`, `--tab-on-fg`, `--tab-fg`, `--tab-off-fg`, `--tab-mark`, `--sel-mark`,
`--list-fg`, `--list-muted`, `--island-bg`, `--island-line`, `--menu-bg`, `--menu-fg`,
`--newtab-bg`, `--newtab-fg`, `--page-bg`, `--page-fg`, `--note-bg`, `--note-fg`, `--tab-op`,
`--tab-hover-op`, `--tab-off-op`, `--list-op`, `--menu-op`, `--btn-op`, `--newtab-op`,
`--font-weight`, `--letter-spacing`, `--icon`, `--mark-w`, `--mark-h`, `--island-radius`,
`--menu-radius`, `--island-w`, `--sel-w`, `--newtab-size`.

- Une variable mise dans `:root` vaut en clair et en sombre ; pour un seul des deux, l'écrire dans
  `@media (prefers-color-scheme: dark)` ou `light`.
- Hauteur de la barre : régler `bar-height`, pas `--bar-h` (la fenêtre ne suivrait pas).
- `--x`, `--xr`, `--l`, `--w`, `--mr`, `--p`, `--banner-h` et `--win-h` sont calculées par Plume : ne pas les définir.

Classes et éléments de la barre :

| Sélecteur | Élément |
|---|---|
| `html.mac`, `html.private`, `html.edit`, `html.blank`, `html.list`, `html.menu`, `html.dlopen`, `html.note`, `html.single` | état : macOS, fenêtre privée, saisie, onglet vide, suggestions ouvertes, menu ouvert, îlot des téléchargements ouvert, message affiché, un seul onglet |
| `body.fs` | plein écran |
| `#back`, `#fwd`, `#new`, `#dl`, `#gear`, `#more`, `#more.on` | boutons précédent, suivant, nouvel onglet, téléchargements, réglages, menu (ouvert) |
| `#dl.on`, `#dl.open`, `#dl.busy`, `#dl.spin`, `#dl .track`, `#dl .ring` | bouton des téléchargements : visible, îlot ouvert, en cours, taille inconnue ; piste et anneau |
| `#pv` | icône de fenêtre privée |
| `html.banner`, `#banner`, `#banner span`, `#banner .set`, `#banner .never` | bandeau « navigateur par défaut » : affiché, boîte, texte, « Définir par défaut », « Ne plus demander » |
| `#tabs`, `.t`, `.t.on`, `.t.off`, `.t.load`, `.t.allow` | onglets : actif, déchargé, en chargement, bloqueur coupé |
| `.t .l`, `.t .x`, `.t .d`, `.t.on::after`, `.t.load::before` | titre, croix, point « bloqueur coupé », trait de l'onglet actif, anneau de chargement |
| `#field`, `#url`, `#ghost`, `#typed`, `#rest` | champ d'adresse, texte ; calque de la complétion : partie tapée (invisible), complétion en gris |
| `#list`, `.s`, `.s.sel`, `.s.sel::before` | suggestions et favoris : ligne, ligne choisie et son trait |
| `.s.search`, `.s.tab`, `.s.hist`, `.s.mark` | genre de ligne : recherche, onglet ouvert, historique, favori |
| `.s .i`, `.s .i1`, `.s .i2`, `.s .a`, `.s mark`, `.s .h` | icône (loupe, onglet), texte, lettres trouvées, détail en gris |
| `#menu`, `#menu hr`, `.mi`, `.mi.sel`, `.mi.sub`, `.ml`, `.mk`, `.ck` | menu ⋯ : séparateur, ligne, choisie, sous-ligne, libellé, raccourci, coche |
| `.mrow`, `.mrow .cur`, `.mrow .pct`, `.sw`, `.sw.on` | rangée de boutons (Zoom, Thème), thème actuel, pourcentage, interrupteur |
| `#dlpanel`, `.dr`, `.dr.active`, `.dr.failed`, `.dempty` | îlot des téléchargements : ligne, en cours, échec, « Aucun téléchargement » |
| `.dr .dn`, `.dr .df`, `.dr .dm`, `.dr .db`, `.dr .db.spin`, `.dr .db i` | bloc de texte, nom, détail en gris, barre de progression, taille inconnue, partie reçue |
| `#note`, `#note.err` | message discret, avertissement |

Pages internes :

| Sélecteur | Élément |
|---|---|
| `body`, `main`, `h1`, `h2`, `.hint` | page, colonne, titre, sous-titre, texte gris (toutes, sauf la page vide, qui n'a que `body`) |
| `button.danger`, `.confirming`, `#clear`, `#confirm`, `#cancel`, `#confirm-clear` | bouton de suppression ; confirmation en cours, effacer, bloc de confirmation, annuler, confirmer |
| `section`, `.row`, `.name`, `input[type=checkbox]` | Réglages : section, rangée, intitulé, interrupteur |
| `#default-section`, `#default-text`, `#default-browser` | Réglages : navigateur par défaut (section, texte, bouton) |
| `#search`, `#adblock`, `#adblock-hint`, `#history-section`, `#history`, `#entries`, `#unload`, `#open-config`, `#reload-config`, `#path` | Réglages : moteur, bloqueur et sa note, historique (section, interrupteur, nombre), déchargement, fichier de configuration (ouvrir, recharger, chemin) |
| `#allowed`, `#bookmarks`, `#bookmarks .host`, `#bookmarks .mv` | Réglages : exceptions du bloqueur, favoris, domaine, boutons ↑ ↓ |
| `#tools`, `.bar`, `#q`, `#list`, `#empty`, `#private`, `body.private` | Historique et Téléchargements : barre d'outils, recherche, liste, liste vide, note de fenêtre privée |
| `.r`, `.r .t`, `.r a`, `.r .h`, `.r button.sure` | Historique : ligne, heure, titre, domaine, « Oublier ce site » à confirmer |
| `#range`, `body.selecting`, `#selbar`, `#count`, `#unselect`, `#remove` | Historique : période ; sélection en cours, sa barre, nombre, annuler, supprimer |
| `.r`, `.r.gone`, `.r .n`, `.r .f`, `.r .m`, `.r .live` | Téléchargements : ligne, fichier disparu, bloc de texte, nom, détail, actions du fichier présent |
| `#active`, `.r.a`, `.a .db`, `.a .db.spin`, `.a .db i` | Téléchargements en cours : bloc, ligne, barre de progression, taille inconnue, partie reçue |
| `#current`, `#status`, `#status.err`, `#actions`, `button.main`, `#notes` | Mise à jour : version installée, état, erreur, boutons, bouton principal, notes de version |

La même feuille sert partout, et quelques noms se répètent : `.t` est un onglet dans la barre mais
l'heure dans l'historique ; `.h`, `#list` et `button` existent aussi des deux côtés. Pour viser un
seul endroit : `#tabs .t`, `body > #list` ou `body:has(> #tabs)` pour la barre, `main .t` ou
`main #list` pour les pages internes, `body:not(:has(*))` pour la page vide.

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
| `new_window` | `cmd+n` | `ctrl+n` |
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
| `open_downloads` | `cmd+alt+l` | `ctrl+j` |
| `autofill_passwords` | `cmd+alt+p` | (n'existe pas) |
| `check_updates` | aucun | aucun (Windows ; n'existe pas sous Linux) |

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
Il propose : nouvel onglet, nouvelle fenêtre, nouvelle fenêtre privée, zoom (− / 100 % / +), bloqueur sur ce site,
moteur de recherche, historique, téléchargements, « Remplir un mot de passe… » (macOS), thème
(système, clair, sombre), réglages, navigateur par défaut (macOS), ouvrir ou recharger le fichier de configuration, et « À propos
de Plume ». Chaque ligne affiche son raccourci actuel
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

Les pages `plume://` (nouvel onglet, réglages, historique, téléchargements, mise à jour) ne s'ouvrent que depuis Plume lui-même : barre
d'adresse, menu, raccourcis, boutons, ou une autre page `plume://`. Un site web ne peut pas y
mener, ni par un lien, une redirection, `window.location`, un formulaire, `window.open` ou un
cadre : la navigation est refusée (et signalée dans le terminal). Les pages internes refusent
aussi d'être affichées dans un cadre. Les liens qui ouvrent une nouvelle fenêtre
(`target=_blank`, `window.open`) s'ouvrent dans un nouvel onglet.

## Navigateur par défaut et liens externes

**macOS** : Plume.app déclare les liens `http` et `https` et les fichiers HTML. Elle doit être dans
**/Applications** pour que macOS l'enregistre et la propose dans Réglages Système › Bureau et
Dock › Navigateur web par défaut.

- Tant que Plume n'est pas le navigateur par défaut, un bandeau le propose sous la barre à chaque
  lancement (jamais en fenêtre privée). « Définir par défaut » affiche la confirmation de macOS ;
  en cas de refus, le bandeau revient au prochain lancement. « Ne plus demander » écrit
  `check-default-browser = false` dans `config.txt`.
- « Définir comme navigateur par défaut » reste disponible dans les Réglages et le menu ⋯.
- Un lien cliqué dans une autre app s'ouvre dans un nouvel onglet de la dernière fenêtre normale
  utilisée, ou dans une nouvelle s'il n'y en a pas ; jamais dans une fenêtre privée. Si Plume
  n'était pas lancé, il s'ouvre à la place de la page d'accueil.

**Ligne de commande** : `plume <url>…` (`plume.exe <url>…` sous Windows) ouvre une ou plusieurs
adresses, avec ou sans `https://`, ou des fichiers HTML. Sous macOS, le programme est
`/Applications/Plume.app/Contents/MacOS/plume`, ou `open -a Plume <url>`.

**Une seule instance** : si Plume tourne déjà, un second lancement lui transmet ses adresses et le
fait passer au premier plan. Les builds de debug (`cargo run`) sont à part.

**Windows** : Plume ne peut pas encore être choisi comme navigateur par défaut (il faut l'inscrire
dans le registre).

Un lien externe suit la même règle qu'un site : `http`, `https` et fichiers HTML seulement, jamais
une page `plume://`.

## Mises à jour

Plume se met à jour tout seul sur macOS et Windows, mais jamais sans votre accord.

- **Quand** : au lancement, au plus une fois par 24 h (puis toutes les 24 h si Plume reste
  ouvert). Aussi avec « Rechercher des mises à jour… », dans le menu Plume (macOS), le menu
  Fichier (Windows) et le menu ⋯ (action `check_updates`).
- **Quoi** (`auto-update`) : `notify` (défaut) affiche « Plume x.y.z est disponible » dans la
  barre ; `download` la télécharge et la vérifie en arrière-plan, puis affiche « Plume x.y.z est
  prête » ; `off` ne cherche jamais tout seul.
- **Installation** : un clic sur le message ouvre `plume://update`, avec les notes de version.
  Seul son bouton « Redémarrer pour mettre à jour » installe : Plume se ferme, se remplace et se
  relance (« Plume x.y.z est installée »).
- **macOS** : Plume.app est remplacée là où elle est installée, d'un seul coup (l'ancienne
  version reste intacte en cas d'échec). Dans un dossier où votre compte n'a pas le droit
  d'écrire, macOS demande le mot de passe d'un administrateur ; en cas de refus, le `.dmg` est
  ouvert pour une installation à la main. La signature ad hoc de la nouvelle app est gardée.
- **Windows** : `plume.exe` est renommé `plume.exe.old` pendant qu'il tourne, le nouveau prend sa
  place (l'ancien est remis en cas d'échec), et `plume.exe.old` est supprimé au lancement suivant.
  Sans droit d'écriture dans son dossier, le nouveau `plume.exe` est montré pour un remplacement
  à la main.

### Sécurité

- Chaque release contient un manifeste `plume-update.txt` (version, fichier de chaque plateforme,
  notes) ; le manifeste, le `.dmg` et le `.zip` sont signés en ed25519, au format minisign
  (`*.minisig`). La clé publique (`assets/update-key.pub`) est intégrée à Plume, qui refuse tout
  fichier mal signé. Le commentaire signé (« plume x.y.z fichier ») lie chaque signature à son
  fichier et à sa version.
- HTTPS seulement, depuis `github.com` et ses serveurs de fichiers
  (`objects.githubusercontent.com`, `release-assets.githubusercontent.com`), redirections
  comprises. Jamais une version inférieure ou égale à celle installée.
- Le dépôt doit être **public** : les fichiers d'une release d'un dépôt privé ne sont pas
  téléchargeables sans compte GitHub.
- Vérifier une signature à la main : `minisign -Vm Plume-x.y.z-macos.dmg -p assets/update-key.pub`.

### Clé de signature

La clé privée est dans le secret GitHub `PLUME_SIGNING_KEY` (PKCS#8 PEM) ; elle n'est jamais dans
le dépôt. Si elle est perdue, plus aucune mise à jour ne pourra être signée : il faudrait une
nouvelle clé et une installation à la main de la version qui l'intègre. Gardez-en une copie hors
ligne (voir la note de release). Nouvelle paire, si besoin : `node scripts/make-update-key.mjs
<fichier>`, puis `gh secret set PLUME_SIGNING_KEY < <fichier>`.

### Tester sans publier

Deux variables d'environnement, lues **par les builds de debug seulement** (un Plume distribué
les ignore) :

- `PLUME_PRETEND_VERSION=0.0.1` : Plume se croit plus ancien (la mise à jour reste vérifiée) ;
- `PLUME_UPDATE_URL=http://127.0.0.1:8765/` : cherche les fichiers sur ce serveur local au lieu
  de GitHub. Seuls `127.0.0.1` et `localhost` sont acceptés ; les signatures sont vérifiées
  comme d'habitude.

1. Lancer le workflow Release à la main (Actions › Release › Run workflow) : il construit et
   signe tout, sans rien publier.
2. Récupérer ses fichiers (un dossier par artefact, regroupés ensuite) :
   `gh run download <id> -D /tmp/plume-update && cd /tmp/plume-update && mv */* .`
3. Les servir : `cd /tmp/plume-update && python3 -m http.server 8765 --bind 127.0.0.1`.
4. Dans le dépôt, mettre un binaire de debug dans une copie de Plume.app, la resigner, puis la
   lancer avec les variables :

   ```sh
   cargo build
   app="$HOME/Desktop/essai-plume/Plume.app"
   mkdir -p "$HOME/Desktop/essai-plume"
   ditto /Applications/Plume.app "$app"
   cp target/debug/plume "$app/Contents/MacOS/plume"
   codesign --force --deep --sign - "$app"
   PLUME_PRETEND_VERSION=0.0.1 PLUME_UPDATE_URL=http://127.0.0.1:8765/ "$app/Contents/MacOS/plume"
   ```

5. ⋯ › Rechercher des mises à jour… › Télécharger › Redémarrer pour mettre à jour : la copie
   d'essai est remplacée par la version release servie, puis relancée. Modifier un octet du
   `.dmg` servi doit faire refuser la mise à jour.

## Mots de passe (macOS)

Plume n'a pas de gestionnaire de mots de passe : il utilise celui du système. Cliquez dans un champ
de connexion, puis ⌥⌘P (action `autofill_passwords`), « Remplir un mot de passe… » dans le menu ⋯
ou Édition > Remplissage automatique > Mots de passe… : le sélecteur de l'app Mots de passe
s'ouvre, Touch ID valide, et l'identifiant choisi est tapé dans le champ. Plume ne voit ni ne garde
rien. Le choix de l'identifiant est manuel : macOS ne propose pas automatiquement ceux du site
dans une app autre que Safari. Sous Windows et Linux, l'action n'existe pas.

## Téléchargements

Un fichier téléchargé est enregistré sans question dans le dossier Téléchargements du système, ou
dans `download-dir`. Avec `download-ask = true`, la boîte de dialogue « Enregistrer » du système
demande où le mettre (macOS et Windows ; refuser annule le téléchargement).

- Nom de fichier nettoyé : sans dossier ni caractère interdit, jamais caché (point initial) ni
  réservé par Windows. Un fichier existant n'est jamais écrasé : « rapport (1).pdf ».
- macOS : le fichier porte l'attribut de quarantaine (`com.apple.quarantine`), comme dans Safari ;
  Plume l'ajoute s'il manque. Gatekeeper le vérifie donc à l'ouverture.
- Pendant le téléchargement, un petit anneau se remplit à droite de la barre (près de ⋯) ; il
  tourne simplement si le serveur n'annonce pas la taille. Un clic ouvre un îlot (comme le menu
  ⋯) : les téléchargements en cours (« 12,4 Mo sur 80 Mo », vitesse, temps restant, Annuler) et
  ceux terminés pendant la session (Ouvrir, Afficher dans le Finder). Le bouton reste une minute
  après le dernier téléchargement.
- À la fin, le message discret de la barre : « Téléchargé : nom.pdf », cliquable pour afficher le
  fichier dans le Finder (l'Explorateur sous Windows) ; en cas d'échec, « Échec du
  téléchargement : nom ».
- Fenêtre privée : le fichier est enregistré, mais rien n'est noté dans la liste.

### Page des téléchargements

`plume://downloads` (⌥⌘L, Ctrl+J ailleurs, action `open_downloads`, ou « Téléchargements » dans
le menu ⋯ et le menu Navigation) : les téléchargements terminés, du plus récent au plus ancien,
avec leur nom, leur taille, leur date et le site d'origine, et une recherche. Les téléchargements
en cours y apparaissent aussi, en haut, mis à jour en direct, avec « Annuler ». Au survol : Ouvrir,
Afficher dans le Finder (le dossier), Retirer de la liste ; « Tout effacer » vide la liste (les
fichiers restent sur le disque). Un fichier déplacé ou supprimé depuis apparaît barré. Même
protection que `plume://history` : seule cette page peut lire la liste, et seuls les fichiers de
la liste peuvent être ouverts.

La liste est un fichier texte, `downloads.txt`, à côté de `history.txt` (1 000 téléchargements au
plus).

Progression : wry ne signale que le début et la fin d'un téléchargement. Plume lit donc la
progression directement auprès du moteur : `WKDownload` et son `NSProgress` sur macOS,
`DownloadOperation` de WebView2 sous Windows (octets reçus, taille, annulation). Ailleurs, ou si
ce n'est pas possible, il suit la taille du fichier sur le disque (sans taille totale ni
annulation).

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

Les fichiers `src/adblock/*.json` sont une adaptation de ces listes, redistribuée sous licence
Creative Commons Attribution-ShareAlike 3.0 (l'une des deux licences proposées par EasyList) ; la
licence MIT de Plume ne s'y applique pas. Détails dans [`NOTICE`](NOTICE).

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

## Icônes

Une plume au trait sur un carré arrondi, en deux variantes : « Papier » (claire : fond blanc,
fine bordure `#e4e4e7`, trait `#18181b`) et « Encre » (sombre : fond `#18181b`, trait `#f4f4f5`).

Sources, dans `assets/icon/` :

- `light.svg`, `dark.svg` : les deux variantes au format de la grille d'icônes macOS (toile 1024,
  carré de 824 à 100 px du bord, rayon 22,5 %, marges transparentes), plume centrée à 66 % du
  carré ;
- `plume.icon` : la même icône pour Icon Composer (macOS 26+), avec un fond et une couleur de trait
  par apparence (claire, sombre) dans `icon.json`. Elle s'ouvre dans Icon Composer (fourni avec
  Xcode). Le tracé y est repris dans `Assets/feather.svg` : à modifier aussi si la plume change.

Fichiers générés, dans `assets/icon/out/` (versionnés, pour empaqueter sans Mac) :

| Fichier | Usage |
|---|---|
| `plume.icns` | macOS antérieur à 26 (variante sombre) |
| `Assets.car` | macOS 26+ : icône claire et sombre, compilée depuis `plume.icon` |
| `plume.ico` | Windows, 16 à 256 px (variante sombre) |
| `png/<n>x<n>/plume.png` | Linux, 16 à 512 px (variante sombre), rangés comme le thème `hicolor` |

Pour Windows et Linux, l'image est recadrée sur le carré (sans les marges propres à macOS). Aux
petites tailles, le trait est épaissi pour ne pas descendre sous 1 px.

### Régénérer les icônes

Sur macOS, après une modification des sources :

```sh
scripts/make-icons
```

Le script n'a besoin que d'outils de macOS (AppKit pour rendre les SVG, `iconutil`) et, pour
`Assets.car`, d'`actool` de Xcode 26 ou plus récent (Xcode complet, pas seulement les Command Line
Tools ; `sudo xcode-select -s /Applications/Xcode.app` s'il n'est pas l'outil actif). Sans Xcode, les
autres fichiers sont générés et le script le signale.

### Plume.app (macOS)

`assets/macos/Info.plist` (sa version, `@VERSION@`, vient de `Cargo.toml`) déclare les deux icônes : `CFBundleIconFile` (`plume.icns`, macOS < 26)
et `CFBundleIconName` (`plume` dans `Assets.car`, macOS 26+, qui suit l'apparence claire ou
sombre). Pour assembler l'application et l'image disque :

```sh
scripts/package-macos     # → dist/Plume-<version>-macos.dmg
```

Le script compile un binaire universel (Apple Silicon et Intel, `lipo` ; cibles
`aarch64-apple-darwin` et `x86_64-apple-darwin` à ajouter avec `rustup target add`), assemble
`target/package/Plume.app` (binaire, `Info.plist` avec la version de `Cargo.toml`, `Assets.car`,
`plume.icns`), la signe ad hoc (`codesign --force --deep --sign -`), puis crée le `.dmg` avec
`hdiutil` : `Plume.app`, un raccourci vers Applications, `LICENSE`, `NOTICE` et, s'il existe,
`THIRD_PARTY_LICENSES` (généré par la CI).

### plume.exe (Windows)

`build.rs` intègre `plume.ico` dans `plume.exe` : il écrit un fichier de ressources compilé
(`plume.res`, icône `RT_GROUP_ICON` 1) que l'éditeur de liens MSVC ajoute à l'exécutable, sans
`rc.exe` ni dépendance de build. En release, Plume est une application graphique (pas de fenêtre de
console) ; `plume.exe --show-default-config` écrit dans la console qui l'a lancé. Pour l'archive :

```powershell
scripts/package-windows.ps1   # → dist/Plume-<version>-windows-x64.zip
```

Elle contient `plume.exe`, `LICENSE`, `NOTICE` et, s'il existe, `THIRD_PARTY_LICENSES`.

Linux : copier `png/<n>x<n>/plume.png` dans `~/.local/share/icons/hicolor/<n>x<n>/apps/` (ou
`/usr/share/icons/hicolor/…`), et mettre `Icon=plume` dans le fichier `.desktop`.

## Publier une release

1. Mettre la version dans `Cargo.toml` et ajouter son entrée `## [x.y.z]` dans `CHANGELOG.md`.
2. Pousser un tag `vx.y.z`. Le workflow `.github/workflows/release.yml` vérifie que le tag
   correspond à `Cargo.toml` et au CHANGELOG, génère `THIRD_PARTY_LICENSES` (cargo-about, `about.toml`,
   `about.hbs`), construit le `.dmg` (runner macOS, `scripts/package-macos`) et le `.zip` (runner
   Windows, `scripts/package-windows.ps1`), puis crée la release GitHub en brouillon avec l'entrée du CHANGELOG.
   Avant la release, le job `sign` écrit le manifeste des mises à jour (`plume-update.txt`) et
   signe le manifeste, le `.dmg` et le `.zip` avec le secret `PLUME_SIGNING_KEY`
   (`scripts/sign-update.mjs`).
3. Vérifier le brouillon sur la page Releases, puis le publier. Plume ne voit une version qu'une
   fois publiée (`releases/latest`), et seulement si le dépôt est public.

Lancé à la main (onglet Actions › Release › Run workflow), le workflow construit et signe tout
sans rien publier : le `.dmg`, le `.zip`, `THIRD_PARTY_LICENSES`, le manifeste et les
signatures sont dans les artefacts du run.

## Licence

Le code de Plume est sous licence MIT, © 2026 Latif Krasniqi (voir [`LICENSE`](LICENSE)). Les listes
de blocage de `src/adblock/`, dérivées d'EasyList, EasyPrivacy et Liste FR, sont sous licence
Creative Commons Attribution-ShareAlike 3.0 (voir [`NOTICE`](NOTICE)).
