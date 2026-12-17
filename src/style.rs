//! Clés de style de config.txt : chacune devient une variable CSS (ou une règle) de
//! l'interface de Plume : barre, suggestions, menu ⋯, pages internes. Jamais dans les sites.
//!
//! Une clé absente garde le style intégré (les fichiers HTML ont la valeur par défaut en
//! repli : `var(--x, défaut)`). Les couleurs existent aussi en `light-<clé>` et `dark-<clé>`.

/// Type de valeur d'une clé de style.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// Couleur #rrggbb, par thème.
    Color,
    /// Opacité de 0 à 1.
    Opacity,
    /// Nombre de px entre deux bornes.
    Px(f64, f64),
    /// Durée en millisecondes (0 à 2000).
    Ms,
    /// Graisse de police (100 à 900).
    Weight,
    /// Une valeur parmi une liste (copiée telle quelle dans la variable).
    Choice(&'static [&'static str]),
    /// true (défaut) ou false : false ajoute la règle CSS donnée.
    Off(&'static str),
}

pub struct StyleKey {
    pub group: &'static str,
    pub key: &'static str,
    /// Variable CSS, sans « -- » (vide pour Kind::Off).
    pub var: &'static str,
    pub kind: Kind,
    /// Valeur par défaut affichée (vide pour une couleur = couleur de base du thème).
    pub default: &'static str,
    pub help: &'static str,
}

const fn k(group: &'static str, key: &'static str, var: &'static str, kind: Kind, default: &'static str, help: &'static str) -> StyleKey {
    StyleKey { group, key, var, kind, default, help }
}

use Kind::*;

pub const STYLE: &[StyleKey] = &[
    // Couleurs des éléments (vide = dérivée des couleurs de base du thème).
    k("Couleurs des éléments", "bar-background", "bar-bg", Color, "", "Fond de la barre ; vide = background."),
    k("Couleurs des éléments", "bar-border-color", "bar-line", Color, "", "Séparateur sous la barre et contours fins ; vide = intégré."),
    k("Couleurs des éléments", "muted-color", "muted", Color, "", "Texte atténué (domaines, raccourcis, icônes) ; vide = foreground à 50 %."),
    k("Couleurs des éléments", "field-background", "field", Color, "", "Fond du champ d'adresse ; vide = intégré."),
    k("Couleurs des éléments", "tab-active-color", "tab-on-fg", Color, "", "Texte de l'onglet actif ; vide = foreground."),
    k("Couleurs des éléments", "tab-inactive-color", "tab-fg", Color, "", "Texte des onglets inactifs ; vide = foreground."),
    k("Couleurs des éléments", "tab-unloaded-color", "tab-off-fg", Color, "", "Texte des onglets déchargés ; vide = foreground."),
    k("Couleurs des éléments", "tab-indicator-color", "tab-mark", Color, "", "Trait sous l'onglet actif ; vide = accent."),
    k("Couleurs des éléments", "selection-indicator-color", "sel-mark", Color, "", "Trait de la ligne choisie (suggestions, menu) ; vide = accent."),
    k("Couleurs des éléments", "suggestion-color", "list-fg", Color, "", "Texte des suggestions et des favoris ; vide = foreground."),
    k("Couleurs des éléments", "suggestion-detail-color", "list-muted", Color, "", "Texte en gris des suggestions (titre, domaine) ; vide = muted-color."),
    k("Couleurs des éléments", "island-background", "island-bg", Color, "", "Fond de l'îlot des suggestions (sur un site) ; vide = background."),
    k("Couleurs des éléments", "island-border-color", "island-line", Color, "", "Contour de l'îlot et du menu ; vide = bar-border-color."),
    k("Couleurs des éléments", "menu-background", "menu-bg", Color, "", "Fond du menu ⋯ ; vide = background."),
    k("Couleurs des éléments", "menu-color", "menu-fg", Color, "", "Texte du menu ⋯ ; vide = foreground."),
    k("Couleurs des éléments", "newtab-background", "newtab-bg", Color, "", "Fond de la page vide ; vide = background."),
    k("Couleurs des éléments", "newtab-color", "newtab-fg", Color, "", "Texte au centre de la page vide ; vide = foreground."),
    k("Couleurs des éléments", "pages-background", "page-bg", Color, "", "Fond des pages Réglages et Historique ; vide = background."),
    k("Couleurs des éléments", "pages-color", "page-fg", Color, "", "Texte des pages Réglages et Historique ; vide = foreground."),
    k("Couleurs des éléments", "notice-background", "note-bg", Color, "", "Fond du message discret de la barre ; vide = intégré."),
    k("Couleurs des éléments", "notice-color", "note-fg", Color, "", "Texte du message discret ; vide = foreground."),
    // Opacités des textes atténués.
    k("Opacités", "tab-inactive-opacity", "tab-op", Opacity, "0.55", "Opacité du titre d'un onglet inactif (0 à 1)."),
    k("Opacités", "tab-hover-opacity", "tab-hover-op", Opacity, "0.8", "Opacité du titre d'un onglet inactif survolé (0 à 1)."),
    k("Opacités", "tab-unloaded-opacity", "tab-off-op", Opacity, "0.35", "Opacité du titre d'un onglet déchargé (0 à 1)."),
    k("Opacités", "suggestion-opacity", "list-op", Opacity, "0.72", "Opacité d'une suggestion ni survolée ni choisie (0 à 1)."),
    k("Opacités", "menu-item-opacity", "menu-op", Opacity, "0.78", "Opacité d'une ligne du menu ⋯ ni survolée ni choisie (0 à 1)."),
    k("Opacités", "button-opacity", "btn-op", Opacity, "0.7", "Opacité des icônes de la barre au repos (0 à 1)."),
    k("Opacités", "newtab-text-opacity", "newtab-op", Opacity, "0.16", "Opacité du texte au centre de la page vide (0 à 1)."),
    // Police.
    k("Police", "font-weight", "font-weight", Weight, "400", "Graisse de la police de l'interface (100 à 900)."),
    k("Police", "letter-spacing", "letter-spacing", Px(-2.0, 4.0), "0", "Interlettrage de l'interface, en px (-2 à 4)."),
    // Barre.
    k("Barre", "bar-border", "", Off("body{border-bottom-color:transparent!important}"), "true", "Séparateur sous la barre (true ou false)."),
    k("Barre", "icon-size", "icon", Px(10.0, 24.0), "14", "Taille des icônes de la barre, en px (10 à 24)."),
    k("Barre", "bar-middle-click", "bar-middle-click", Choice(&["new-tab", "none"]), "new-tab", "Clic molette dans le vide de la barre : new-tab ou none."),
    k("Barre", "bar-double-click", "bar-double-click", Choice(&["zoom", "new-tab", "none"]), "zoom", "Double-clic dans le vide de la barre : zoom (comme une barre de titre), new-tab ou none."),
    // Onglets.
    k("Onglets", "tab-indicator-width", "mark-w", Px(0.0, 200.0), "18", "Largeur du trait sous l'onglet actif, en px (0 = aucun trait)."),
    k("Onglets", "tab-indicator-thickness", "mark-h", Px(1.0, 6.0), "2", "Épaisseur du trait sous l'onglet actif, en px (1 à 6)."),
    // Formes.
    k("Formes", "island-radius", "island-radius", Px(0.0, 32.0), "12", "Rayon des coins de l'îlot des suggestions, en px (0 à 32)."),
    k("Formes", "menu-radius", "menu-radius", Px(0.0, 32.0), "12", "Rayon des coins du menu ⋯, en px (0 à 32)."),
    k("Formes", "island-width", "island-w", Px(240.0, 1600.0), "720", "Largeur maximale de l'îlot des suggestions, en px (240 à 1600)."),
    k("Formes", "shadow", "", Off("#list,#menu,#dlpanel{box-shadow:none!important}"), "true", "Ombre sous les îlots et le menu (true ou false)."),
    k("Formes", "selection-indicator-thickness", "sel-w", Px(1.0, 6.0), "2", "Épaisseur du trait de la ligne choisie, en px (1 à 6)."),
    // Animations.
    k("Animations", "animations", "", Off("*,*::before,*::after{transition:none!important;animation:none!important}"), "true", "Animations et transitions de l'interface (true ou false)."),
    k("Animations", "animation-duration", "dur", Ms, "150", "Durée des transitions, en ms (0 à 2000)."),
    // Page vide.
    k("Page vide", "newtab-text-size", "newtab-size", Px(8.0, 96.0), "12", "Taille du texte au centre de la page vide, en px (8 à 96)."),
    k("Page vide", "bookmarks-align", "marks-align", Choice(&["left", "center"]), "left", "Liste des favoris : left (alignée sur le texte du champ) ou center."),
];

/// Clé de style et thème visé : `light-<clé>` et `dark-<clé>` pour les couleurs.
pub enum Scheme {
    Both,
    Light,
    Dark,
}

pub fn find(key: &str) -> Option<(&'static StyleKey, Scheme)> {
    if let Some(s) = STYLE.iter().find(|s| s.key == key) {
        return Some((s, Scheme::Both));
    }
    for (prefix, scheme) in [("light-", Scheme::Light), ("dark-", Scheme::Dark)] {
        if let Some(rest) = key.strip_prefix(prefix)
            && let Some(s) = STYLE.iter().find(|s| s.key == rest && s.kind == Color)
        {
            return Some((s, scheme));
        }
    }
    None
}

fn num(v: &str, min: f64, max: f64, unit: &str) -> Result<f64, String> {
    v.trim_end_matches(unit)
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite() && (min..=max).contains(n))
        .ok_or_else(|| format!("nombre entre {min} et {max} attendu"))
}

/// Valeur CSS d'une clé (hors couleurs) ; `Ok(None)` = valeur vide, style intégré.
pub fn css_value(kind: Kind, v: &str) -> Result<Option<String>, String> {
    if v.is_empty() {
        return Ok(None);
    }
    Ok(Some(match kind {
        Color => unreachable!("couleurs lues par config.rs"),
        Opacity => num(v, 0.0, 1.0, "")?.to_string(),
        Px(min, max) => format!("{}px", num(v, min, max, "px")?),
        Ms => format!("{}ms", num(v, 0.0, 2000.0, "ms")?),
        Weight => (num(v, 100.0, 900.0, "")? as u32).to_string(),
        Choice(list) => {
            let v = v.to_ascii_lowercase();
            if !list.contains(&v.as_str()) {
                return Err(format!("{} attendu", list.join(" ou ")));
            }
            v
        }
        Off(_) => match v.to_ascii_lowercase().as_str() {
            "true" | "on" | "yes" | "1" => "true".into(),
            "false" | "off" | "no" | "0" => "false".into(),
            _ => return Err("true ou false attendu".into()),
        },
    }))
}

/// Thèmes intégrés : (nom, contenu). Un fichier du dossier themes/ du même nom les remplace.
pub const THEMES: &[(&str, &str)] = &[
    ("plume", "# Plume : les couleurs intégrées (gris neutres).\n"),
    (
        "graphite",
        "# Graphite : gris froids, contraste doux.\n\
         light-background = #e9eaec\nlight-foreground = #26282b\nlight-bar-background = #e2e4e7\n\
         dark-background = #1b1c1f\ndark-foreground = #d9dbe0\ndark-bar-background = #202226\n",
    ),
    (
        "sepia",
        "# Sépia : papier chaud en clair, brun profond en sombre.\n\
         light-background = #f3ece0\nlight-foreground = #3b3128\nlight-field-background = #fbf7f0\n\
         dark-background = #211c17\ndark-foreground = #e6dccd\ndark-field-background = #2c261f\n",
    ),
    (
        "ink",
        "# Encre : noir et blanc francs, contraste élevé.\n\
         light-background = #ffffff\nlight-foreground = #000000\nlight-muted-color = #555555\n\
         dark-background = #000000\ndark-foreground = #ffffff\ndark-muted-color = #aaaaaa\n\
         tab-inactive-opacity = 0.6\nsuggestion-opacity = 0.85\n",
    ),
];

/// Nom de thème acceptable (fichier du dossier themes/) : lettres, chiffres, « - », « _ », espaces.
pub fn valid_theme_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ' ' | '.'))
        && !name.starts_with('.')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values() {
        assert_eq!(css_value(Opacity, "0.5"), Ok(Some("0.5".into())));
        assert!(css_value(Opacity, "2").is_err());
        assert_eq!(css_value(Px(0.0, 32.0), "8px"), Ok(Some("8px".into())));
        assert_eq!(css_value(Ms, "0"), Ok(Some("0ms".into())));
        assert_eq!(css_value(Weight, "550"), Ok(Some("550".into())));
        assert_eq!(css_value(Choice(&["a", "b"]), "B"), Ok(Some("b".into())));
        assert!(css_value(Choice(&["a", "b"]), "c;}").is_err());
        assert_eq!(css_value(Off(""), "off"), Ok(Some("false".into())));
        assert_eq!(css_value(Px(0.0, 1.0), ""), Ok(None));
    }

    #[test]
    fn keys_are_unique_and_found() {
        for (i, s) in STYLE.iter().enumerate() {
            assert!(STYLE[i + 1..].iter().all(|o| o.key != s.key), "{}", s.key);
            assert!(find(s.key).is_some());
        }
        assert!(matches!(find("dark-menu-background"), Some((s, Scheme::Dark)) if s.var == "menu-bg"));
        assert!(find("dark-island-radius").is_none()); // préfixe réservé aux couleurs
        assert!(valid_theme_name("my theme-2") && !valid_theme_name("../x") && !valid_theme_name("a/b"));
    }
}
