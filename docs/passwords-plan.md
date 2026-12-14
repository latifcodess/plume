# Mots de passe dans Plume : enquête et plan

Objectif : comme dans Safari, cliquer dans un champ de connexion, valider avec Touch ID, et voir
l'identifiant de l'app Mots de passe (Trousseau iCloud) rempli ; proposer aussi d'enregistrer un
nouvel identifiant.

Rien n'est codé. Ce document attend un accord avant la première ligne de code.

> **En pause (décision du 14 décembre 2026).** Le menu système Édition > Remplissage automatique >
> Mots de passe… fonctionne dans Plume. Plume l'expose désormais par l'action
> `autofill_passwords` (⌥⌘P, menu ⋯), qui envoie la même commande AppKit
> (`_handleInsertFromPasswordsCommand:`). Le plan B (gestionnaire propre à Plume) n'est pas
> commencé.
>
> **À faire dès macOS 27** : passer à l'API d'AutoFill de WebKit
> (`WKContentWorldConfiguration.autofillScriptingEnabled`, `API_AVAILABLE(macos(27.0))`). Il
> faudra vérifier dans la documentation finale ce qu'elle déclenche et quelle source
> d'identifiants elle utilise, puis prototyper. Le but : suggestions liées au site, sans choix
> manuel, et remplissage depuis un monde isolé (`WKContentWorld`) invisible pour la page.

## 1. Enquête

Fait sur la machine de développement, en lecture seule : macOS 26.6.2, SDK de Xcode 27.2, Plume
installé dans /Applications, signé ad hoc, sans entitlements ni Team ID.

### Le processus « AutoFill (plume) »

- C'est `AutoFillPanelService`, dans `/System/Library/PrivateFrameworks/AutoFillUI.framework`. Il
  porte l'entitlement privé `com.apple.rti-autofill` (RTI : *Remote Text Input*).
- Il s'agit de l'interface du **remplissage automatique système** : celui qui, depuis macOS 14,
  propose contacts et mots de passe dans les champs de texte de n'importe quelle app, avec le
  menu Édition > Remplissage automatique.
- Le système le lance pour Plume parce que la saisie de texte de WKWebView passe par ce
  mécanisme. Plume n'a rien demandé : le menu Édition standard (muda) suffit pour qu'AppKit y
  ajoute ses entrées.
- **Ce qui l'active** : un champ texte qui a le focus, et le menu Édition.
- **Ce qui le bloque ou le limite** :
  - dans une app tierce, rien ne relie automatiquement le champ au domaine du site ;
  - les suggestions par domaine sont réservées à Safari, ou aux apps liées à leurs domaines par
    *associated domains* ;
  - Plume ne peut ni le déclencher ni le piloter avec une API publique avant macOS 27 (voir
    ci-dessous).
- **Non vérifié, à tester à la main** : dans un champ de connexion d'une page web, Édition >
  Remplissage automatique > Mots de passe… ouvre-t-il le panneau de l'app Mots de passe, et le
  choix d'un identifiant le remplit-il ? C'est la seule voie iCloud ouverte dès aujourd'hui,
  sans une ligne de code.

### WebKit : remplissage automatique scriptable (macOS 27)

- Le SDK 27 ajoute `WKContentWorldConfiguration.autofillScriptingEnabled` (`API_AVAILABLE(macos(27.0))`).
  Il expose aux scripts d'un monde isolé (`WKContentWorld`) la « capacité de déclencher le
  remplissage automatique ». Le site, lui, ne gagne rien.
- C'est précisément l'outil qu'il faudrait, mais il est **indisponible sur macOS 26**, et sa
  documentation ne dit pas encore quelle source d'identifiants il utilise. À réévaluer à la
  sortie de macOS 27.

### API Apple pour un navigateur tiers

| API | Ce qu'elle permet | Exigences |
|---|---|---|
| Remplissage automatique système (menu Édition) | Choisir un mot de passe de l'app Mots de passe avec Touch ID et le taper dans le champ actif | Rien. Marche en signature ad hoc. Pas de suggestion selon le site. |
| `ASAuthorizationPasswordProvider` / `ASAuthorizationPasswordRequest` | Identifiants enregistrés pour les domaines **de l'app** | Entitlement `com.apple.developer.associated-domains` et fichier `apple-app-site-association` **sur le site**. Inutilisable pour un navigateur. Compte payant. |
| `ASAuthorizationWebBrowserPublicKeyCredentialManager` + `ASAuthorizationWebBrowserPlatformPublicKeyCredentialProvider` (macOS 13.3 et 13.5) | **Passkeys** iCloud pour **n'importe quel site**, au nom d'un navigateur. Avec cet entitlement, le WebAuthn de WKWebView marche aussi pour tous les sites. | Entitlement restreint `com.apple.developer.web-browser.public-key-credential`, accordé par Apple sur demande (formulaire « navigateur web sur macOS », rôle Account Holder). Il faut l'Apple Developer Program payant (99 $/an), un profil de provisionnement et une signature Developer ID, plus la notarisation. **Passkeys seulement, pas de mots de passe.** |
| Extension de fournisseur d'identifiants (`ASCredentialProviderViewController`) | Sens inverse : un gestionnaire fournit ses identifiants **au système** | Sans objet pour lire l'app Mots de passe. |
| Extension « Mots de passe iCloud » (Chrome, Edge) | Remplissage de mots de passe dans Chromium | Protocole privé avec `PasswordManagerBrowserExtensionHelper`. Son manifeste n'accepte que deux identifiants d'extension Chrome (`allowed_origins`). Non public et non utilisable par Plume. **Écarté.** |

**Conclusion** : aucune API publique ne permet à un navigateur tiers de lire les **mots de
passe** de l'app Mots de passe pour un site quelconque. Seules les **passkeys** le sont, et
seulement avec un entitlement restreint.

### Ce qui est possible

**Maintenant, en signature ad hoc :**
- le menu système Édition > Remplissage automatique > Mots de passe…, si le test manuel confirme
  qu'il remplit les champs web ;
- un gestionnaire propre à Plume (plan B), avec ses limites de Trousseau décrites plus bas ;
- **pas** de passkeys iCloud.

**Avec un compte Developer :**
- passkeys iCloud et WebAuthn pour tous les sites, si Apple accorde l'entitlement ;
- un plan B plus solide : Trousseau « protection des données », et Touch ID imposé par le
  système et non par Plume ;
- toujours **pas** de mots de passe iCloud.

**macOS 27 :** à réévaluer avec `autofillScriptingEnabled`.

## 2. Plan B : gestionnaire de Plume

macOS d'abord. Windows plus tard (Gestionnaire d'identifiants et Windows Hello), hors de ce plan.

### Principes

- **Stockage**
  - Uniquement dans le Trousseau macOS, en éléments `kSecClassInternetPassword` (serveur,
    protocole https, port, compte, libellé « Plume »). Jamais dans un fichier, jamais dans
    `config.txt`, jamais dans les journaux.
  - Sans Team ID, Plume n'a droit qu'au Trousseau « session » (fichier `login.keychain`).
    L'accès y est réservé à la signature de Plume (liste de contrôle d'accès).
  - Avec un compte Developer : Trousseau « protection des données »
    (`kSecUseDataProtectionKeychain`) et `kSecAttrAccessControl` avec `biometryCurrentSet`.
    Touch ID est alors exigé par le Secure Enclave lui-même.
- **Déverrouillage**
  - `LAContext evaluatePolicy:` (LocalAuthentication) avant chaque remplissage, avant chaque
    enregistrement et à l'ouverture de la liste.
  - On utilise `deviceOwnerAuthentication`, pour que le mot de passe de session serve de
    secours (Mac sans capteur ou capot fermé).
  - En ad hoc, c'est une barrière d'interface et non cryptographique : un autre processus signé
    comme Plume pourrait lire l'élément. On le dit clairement dans le README.
- **Remplissage**
  - Toujours sur une action de l'utilisateur : raccourci (action `fill_password`), ligne du menu
    ⋯, ou petite clé dans la barre quand la page contient un champ mot de passe.
  - Jamais automatiquement au chargement de la page.
- **Correspondance d'origine exacte**
  - Le schéma, l'hôte et le port du **document principal** doivent être identiques à ceux de
    l'identifiant.
  - Pas de sous-domaines voisins, pas de « www. » implicite.
  - Les variantes passent par un choix explicite dans la liste.
- **Refus**
  - en http ;
  - dans un cadre d'un autre domaine que la page ;
  - dans un champ caché ou hors de l'écran (taille nulle, `visibility`, `opacity`, `display`,
    ancêtre masqué, hors du viewport) ;
  - si la page a changé d'origine entre la demande et le remplissage. Rust revérifie l'URL de
    l'onglet après Touch ID.
- **Monde isolé**
  - Les scripts tournent dans un `WKContentWorld` nommé (`plume-passwords`), invisible pour le
    site : il ne voit ni les fonctions ni les variables de Plume.
  - Les messages vers Rust passent par un gestionnaire enregistré **dans ce seul monde**
    (`addScriptMessageHandler:contentWorld:name:`). Un site ne peut donc pas en fabriquer.
  - wry ne sait pas exécuter de script ailleurs que dans le monde de la page. Plume appelle donc
    directement le WKWebView (`webview()` de wry, puis
    `evaluateJavaScript:inFrame:inContentWorld:` via objc2).
- **Fenêtre privée** : rien du tout. Ni remplissage, ni proposition d'enregistrer, ni clé dans la
  barre.

> Note : c'est du JavaScript dans les pages, ce que Plume s'interdit jusqu'ici. Il reste limité
> au monde isolé, et n'est exécuté qu'à la demande, sauf la détection d'envoi de formulaire
> (étape 5), qui doit tourner sur chaque page https pour proposer l'enregistrement. Cette étape
> peut être désactivée (`password-save-offer = false`).

### Import du CSV de l'app Mots de passe

- Dans l'app Mots de passe : Fichier > Exporter tous les mots de passe. Le fichier a les colonnes
  `Title,URL,Username,Password,Notes,OTPAuth`.
- Lecteur CSV écrit à la main (guillemets, virgules et retours à la ligne dans les champs), avec
  des tests et sans crate.
- Import après Touch ID. Les entrées non https sont ignorées et comptées ; les doublons
  (origine et compte) ne sont pas réécrasés sans le demander.
- À la fin, un message conseille de supprimer le CSV, qui est en clair, et propose de le mettre à
  la Corbeille. Plume ne garde aucune copie.

### Enregistrer un nouvel identifiant

- Le script du monde isolé repère l'envoi d'un formulaire contenant un mot de passe, en https,
  dans le cadre principal.
- Il garde le couple en mémoire, dans le monde isolé, et prévient Rust.
- Plume propose alors un message discret dans la barre : « Enregistrer le mot de passe pour
  exemple.com ? ». Un clic, puis Touch ID, puis l'écriture dans le Trousseau.
- Sans réponse, rien n'est écrit et le couple est oublié.

## 3. Dépendances, coût, risques, étapes

### Piste A : iCloud

**Dépendances :**
- aucune crate ;
- l'Apple Developer Program (99 $/an), avec le rôle Account Holder pour la demande
  d'entitlement ;
- un certificat Developer ID et la notarisation, dans le CI : secrets GitHub et `notarytool` ;
- un profil de provisionnement intégré dans `Plume.app` ;
- un fichier d'entitlements.

**Coût :**
- code : très faible, WKWebView gère WebAuthn une fois l'entitlement accordé ;
- administratif : élevé, et le délai d'Apple est imprévisible (des développeurs rapportent des
  semaines d'attente).

**Risques :**
- refus ou attente de l'entitlement ;
- signature et notarisation à maintenir dans le CI ;
- les mots de passe ne sont toujours pas couverts.

**Étapes :**
1. Aujourd'hui, sans code : tester le menu Édition > Remplissage automatique > Mots de passe…
   dans un formulaire web.
2. Si les passkeys valent l'investissement : inscription, demande d'entitlement, signature
   Developer ID et notarisation dans `release.yml`, fichier d'entitlements, test WebAuthn.
3. macOS 27 : prototype avec `autofillScriptingEnabled`.

### Piste B : gestionnaire de Plume

**Dépendances :** aucune crate nouvelle.
- `Security.framework` en appels C (`extern "C"`, comme `getxattr` pour la quarantaine), avec
  `core-foundation`, déjà dans l'arbre.
- `LocalAuthentication` via le runtime objc2 (`LAContext`) et `block2`, déjà présents.
- `WKContentWorld` et les gestionnaires de messages : features en plus sur `objc2-web-kit`.

**Coût :** de l'ordre de 6 étapes de la taille des téléchargements. Le monde isolé et le
remplissage fiable (React, champs en plusieurs étapes) en sont les parties les plus longues.

**Risques :**
- **Invites du Trousseau à chaque nouvelle version** : en ad hoc, l'accès au Trousseau est lié à
  l'empreinte exacte du binaire. Chaque build fait donc redemander « plume veut utiliser le
  trousseau ». Parades possibles :
  - un certificat de signature auto-signé stable, que tu crées une fois dans Trousseau d'accès,
    sans compte payant ;
  - ou Developer ID.
- **Touch ID non cryptographique en ad hoc** (voir Principes).
- **Détection des formulaires** : formulaires en deux étapes (identifiant puis mot de passe),
  champs créés dynamiquement, frameworks qui ignorent `value=`. Il faut envoyer les événements
  `input` et `change`, et accepter que certains sites résistent.
- **Connexions dans un cadre d'un autre domaine** (SSO intégré) : refusées par principe, donc non
  remplies.
- **Surface d'attaque** : un bug dans le monde isolé ou dans la vérification d'origine expose
  des secrets. Il faut une revue de sécurité (`/security-review`) avant toute release.

**Étapes (un commit chacune, sans push) :**
1. `passwords.rs` pur et testé : modèle, origine exacte (schéma, hôte, port), lecteur CSV de
   l'app Mots de passe, règles de refus (http, autre domaine). Aucun accès au système.
2. Trousseau et Touch ID : appels `SecItem*` et `LAContext` derrière un trait, pour que les tests
   n'écrivent jamais dans le vrai Trousseau. Test manuel avec un élément de test que tu supprimes
   ensuite.
3. Monde isolé : exécution de scripts dans `plume-passwords` et gestionnaire de messages limité
   à ce monde. Détection du formulaire de connexion visible, dans le cadre principal.
4. Remplissage : action `fill_password` (raccourci, menu ⋯, clé dans la barre), îlot de choix du
   compte, Touch ID, revérification de l'URL, remplissage.
5. Enregistrement : détection de l'envoi de formulaire, message « Enregistrer… ? », Touch ID,
   écriture. Réglage `password-save-offer`.
6. Page `plume://passwords` : liste (sans afficher les mots de passe, sauf après Touch ID),
   suppression, import CSV. Puis README, `--show-default-config` et CHANGELOG.

## Sources

- [Apple Developer Forums : demande de l'entitlement web-browser.public-key-credential pour une app WKWebView](https://developer.apple.com/forums/thread/829169)
- [Apple Developer Forums : entitlement « issued » mais toujours « Submitted »](https://developer.apple.com/forums/thread/852550)
- [Apple Developer Forums : demande en attente depuis le 27 octobre](https://developer.apple.com/forums/thread/856866)
- [Documentation : ASAuthorizationWebBrowserPublicKeyCredentialManager](https://developer.apple.com/tutorials/data/documentation/authenticationservices/asauthorizationwebbrowserpublickeycredentialmanager.md)
- [Mozilla Bugzilla 1856067 (passkeys macOS, entitlement restreint)](https://bugzilla.mozilla.org/show_bug.cgi?id=1856067)
- [Entitlements de Chrome](https://chromium.googlesource.com/chromium/src/+/lkgr/chrome/app/app-entitlements-chrome.plist)
- [Apple Developer Forums : remplissage iCloud pour les navigateurs Chromium](https://developer.apple.com/forums/thread/775904)
- [Guide Mots de passe : navigateurs tiers](https://support.apple.com/guide/passwords/mchlf7ac261e/mac)
- [Apple Platform Security : extensions de fournisseur d'identifiants](https://support.apple.com/en-au/guide/security/sec6319ac7b9/web)
