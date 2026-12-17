# Changelog

Les changements notables de Plume. Format inspiré de [Keep a Changelog](https://keepachangelog.com/fr/1.1.0/) ;
versions selon [Semantic Versioning](https://semver.org/lang/fr/).

## [0.3.0] - 2026-12-17

### Ajouté
- macOS : Plume peut devenir le navigateur par défaut. Liens http(s) et fichiers HTML déclarés et
  reçus du système, ouverts dans une fenêtre normale, jamais privée ; bandeau discret au lancement (`check-default-browser`), bouton dans les
  Réglages et le menu ⋯.
- `plume <url>` ouvre une adresse ou un fichier HTML. Une seule instance : un second lancement
  transmet ses adresses au Plume qui tourne déjà.

### Corrigé
- La page reste visible autour de l'îlot des téléchargements, au lieu d'un fond opaque sur toute la
  largeur.
- `shadow = false` retire aussi l'ombre de l'îlot des téléchargements.

## [0.2.0] - 2026-12-16

Première version publiée : elle contient aussi tout ce qui est décrit sous 0.1.0, restée à l'état
de brouillon. Sous Windows, la mise à jour intégrée n'a pas encore été essayée sur un vrai PC.

### Ajouté
- Mises à jour intégrées (macOS et Windows) : recherche au lancement (une fois par 24 h) et par
  « Rechercher des mises à jour… » ; `auto-update` = notify, download ou off ; page
  `plume://update` avec les notes de version ; installation seulement sur demande, atomique,
  puis relance. Fichiers signés en ed25519 (minisign), vérifiés avec la clé intégrée ; HTTPS
  et GitHub seulement ; jamais de version inférieure ou égale.
- ⌥⌘P (action `autofill_passwords`, macOS) : sélecteur de mots de passe du système, comme
  Édition > Remplissage automatique > Mots de passe… ; aussi « Remplir un mot de passe… » dans le
  menu ⋯ et le menu Édition.
- ⌘N (Ctrl+N ailleurs, action `new_window`) : nouvelle fenêtre normale, avec un nouvel onglet en
  mode saisie ; aussi dans le menu Fichier et le menu ⋯.
- Téléchargements détaillés : anneau de progression dans la barre (animé si la taille est
  inconnue) et îlot des téléchargements en cours et récents (« 12,4 Mo sur 80 Mo », vitesse,
  temps restant, Annuler, Ouvrir, Afficher dans le dossier) ; en cours aussi dans
  `plume://downloads`, en direct. Progression lue auprès du moteur (`WKDownload` sur macOS,
  WebView2 sous Windows), rafraîchie 4 fois par seconde au plus, seulement pendant un
  téléchargement.

### Corrigé
- macOS : les items ajoutés par le système aux menus (Remplissage automatique, Outils
  d'écriture, Dictée, Emoji et symboles) s'affichent dans la langue du système, plus en anglais.

## [0.1.0] - 2026-12-13 (non publiée)

Première version : un navigateur ultra-léger en Rust (tao + wry), sur le moteur web du
système (WebKit sur macOS, WebView2 sur Windows).

### Navigation
- Barre unique et compacte : onglets sans fond, trait sous l'onglet actif, champ d'adresse qui
  remplace les onglets pendant la saisie, boutons précédent et suivant.
- Onglets inactifs déchargés après quelques minutes (`unload-after`) et rechargés au retour.
- Suggestions pendant la saisie : recherche ou adresse, onglets ouverts, favoris, historique ;
  complétion en ligne du domaine le plus visité.
- Raccourcis de recherche (`search-shortcut`, ex. « yt chat ») et choix du moteur.
- Zoom par onglet, zoom par défaut et zoom mémorisé par site (options).
- Fenêtres privées : barre teintée, rien n'est écrit sur le disque.

### Favoris, historique et téléchargements
- Favoris (`bookmarks.txt`) affichés sur la page vide, ⌘D pour ajouter ou retirer une page.
- Page `plume://history` (⌘Y) : visites par jour, recherche, suppression d'une page, d'une
  sélection, d'un site ou d'une période.
- Téléchargements enregistrés sans question dans le dossier Téléchargements (`download-dir`), ou
  à l'endroit choisi (`download-ask`) ; nom nettoyé, jamais d'écrasement, quarantaine sur macOS.
- Indicateur discret pendant un téléchargement, message « Téléchargé : … » cliquable, et page
  `plume://downloads` (⌥⌘L) : ouvrir, afficher dans le dossier, retirer, tout effacer.

### Personnalisation
- Configuration en texte (`config.txt`), à la manière de Ghostty, rechargée à chaud ; page de
  Réglages qui modifie le même fichier ; `plume --show-default-config`.
- Thèmes de couleurs (`plume`, `graphite`, `sepia`, `ink`, ou fichiers du dossier `themes/`), un par
  apparence claire et sombre.
- Couleurs, opacités, formes, police, animations, comportement des onglets et des suggestions,
  taille de fenêtre, user-agent réglables ; CSS de l'interface (`ui-css`).
- Raccourcis clavier configurables (`keybind`) et menu ⋯.

### Confidentialité
- Bloqueur de pubs et de traqueurs (macOS), d'après EasyList, EasyPrivacy et Liste FR ;
  exceptions par site (⇧⌘B).
- Historique désactivable et effaçable à la fermeture (`clear-history-on-exit`).
- Pages internes `plume://` inaccessibles depuis les sites.

### Distribution
- Icône claire et sombre (macOS 26+), `plume.icns`, `plume.ico` intégré à `plume.exe`.
- `Plume-0.1.0-macos.dmg` (Apple Silicon et Intel, signé ad hoc) et
  `Plume-0.1.0-windows-x64.zip`, avec `LICENSE`, `NOTICE` et `THIRD_PARTY_LICENSES`.
- Code sous licence MIT ; listes de blocage sous CC BY-SA 3.0.

[0.3.0]: https://github.com/latifcodess/plume/releases/tag/v0.3.0
[0.2.0]: https://github.com/latifcodess/plume/releases/tag/v0.2.0
