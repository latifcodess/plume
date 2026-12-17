//! Barre et IPC : messages de la barre, saisie (adresse ou recherche), suggestions, rendu des
//! onglets et contenu du menu ⋯.

use std::fmt::Write;

use wry::WebView;

use crate::{
    App,
    Msg,
    adblock::{self, Blocker, Temp},
    bookmarks::{self, Bookmark},
    config::{self, Action, Config, ENGINES},
    history::{self, History},
    is_newtab,
    library::bookmarkable,
    local_page,
    settings,
    window::Tab,
};

/// URL de recherche : {q} remplacé par le texte encodé.
pub(crate) fn search_url(template: &str, q: &str) -> String {
    template.replace("{q}", &urlencoding::encode(q))
}

/// Nom affiché du moteur : celui de ENGINES, sinon le domaine de l'URL personnalisée.
pub(crate) fn engine_label(template: &str) -> String {
    match ENGINES.iter().find(|e| e.2 == template) {
        Some(e) => e.1.into(),
        None => adblock::host(template).unwrap_or_else(|| "le moteur de recherche".into()),
    }
}

/// Page de résultats d'un moteur (prédéfini ou actuel) : jamais enregistrée dans l'historique.
pub(crate) fn is_search_url(url: &str, template: &str) -> bool {
    let prefix = |t: &str| t.split("{q}").next().unwrap_or(t).to_owned();
    ENGINES.iter().map(|e| prefix(e.2)).chain([prefix(template)]).any(|p| !p.is_empty() && url.starts_with(&p))
}

/// Le texte tapé est une adresse (sinon c'est une recherche) : même règle que `normalize`.
pub(crate) fn is_address(input: &str) -> bool {
    let s = input.trim();
    s.contains("://") || (s.contains('.') && !s.contains(' '))
}

pub(crate) fn normalize(input: &str, search: &str) -> String {
    let s = input.trim();
    if s.contains("://") {
        s.into()
    } else if is_address(s) {
        format!("https://{s}")
    } else {
        search_url(search, s)
    }
}

/// Littéral de chaîne JS sûr : les titres viennent des pages, donc non fiables.
pub(crate) fn js_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c < ' ' || c == '\u{2028}' || c == '\u{2029}' => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Messages de la barre (IPC) ; réutilisé par le menu pour les mêmes actions.
pub(crate) fn parse_ipc(body: &str) -> Option<Msg> {
    Some(match body.split_once(':') {
        Some(("go", url)) => Msg::Navigate(url.into()),
        Some(("open", url)) => Msg::OpenNew(url.into()),
        Some(("tab", i)) => Msg::Switch(i.parse().ok()?),
        Some(("close", i)) => Msg::CloseAt(i.parse().ok()?),
        Some(("q", text)) => Msg::Query(text.into()),
        Some(("list", h)) => Msg::Overlay(h.parse::<f64>().ok().filter(|h| h.is_finite())?.max(0.0)),
        _ if body == "new" => Msg::NewTab,
        _ if body == "close" => Msg::CloseTab,
        _ if body == "drag" => Msg::Drag,
        _ if body == "zoom" => Msg::Zoom,
        _ if body == "ready" => Msg::BarReady,
        // Menu ⋯ de la barre.
        Some(("act", name)) => Msg::Action(Action::parse(name)?),
        Some(("set", setting)) => Msg::Settings(settings::parse(setting)?),
        _ if body == "menu" => Msg::MenuState(false),
        _ if body == "page" => Msg::FocusPage,
        _ if body == "about" => Msg::About,
        Some(("dl-open", id)) => Msg::RecentDownload(id.parse().ok()?, false),
        Some(("dl-reveal", id)) => Msg::RecentDownload(id.parse().ok()?, true),
        _ if body == "update-open" => Msg::OpenUpdate,
        Some(("dl-cancel", id)) => Msg::CancelDownload(id.parse().ok()?),
        _ => return None,
    })
}

/// URL affichée dans les suggestions : sans « https:// », « http:// » ni « www. », et sans le
/// « / » final d'une page d'accueil (« https://www.lemonde.fr/ » → « lemonde.fr »).
pub(crate) fn display_url(url: &str) -> String {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")).unwrap_or(url);
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    match rest.split_once('/') {
        Some((host, "")) => host.to_owned(),
        _ => rest.to_owned(),
    }
}

/// Ligne de suggestion : (genre, texte principal, info en gris, cible).
/// - « go » : adresse tapée, sans info ; cible = URL.
/// - « search » : texte tapé, info = nom du moteur ; cible = URL de recherche.
/// - « tab » et « hist » : URL sans schéma ni « www. », info = titre ; cible = indice de
///   l'onglet (tab) ou URL (hist).
/// - « mark » : nom du favori, info = domaine ; cible = URL.
pub(crate) type Suggestion = (&'static str, String, String, String);

/// Lignes « mark » d'une liste de favoris (liste de la page vide).
pub(crate) fn bookmark_rows<'a>(marks: impl Iterator<Item = &'a Bookmark>) -> Vec<Suggestion> {
    marks.map(|b| ("mark", b.name.clone(), bookmarks::host(&b.url).to_owned(), b.url.clone())).collect()
}

/// Raccourci de recherche en tête du texte (« yt chat ») : (mot, texte cherché, modèle d'URL).
pub(crate) fn shortcut<'a>(text: &'a str, shortcuts: &'a [(String, String)]) -> Option<(&'a str, &'a str, &'a str)> {
    let (word, rest) = text.trim().split_once(char::is_whitespace)?;
    let rest = rest.trim();
    let (w, tpl) = shortcuts.iter().find(|(w, _)| w.as_str() == word.to_lowercase())?;
    (!rest.is_empty()).then_some((w.as_str(), rest, tpl.as_str()))
}

/// Adresse à ouvrir pour le texte tapé : raccourci de recherche, adresse, ou recherche.
pub(crate) fn resolve(input: &str, cfg: &Config) -> String {
    match shortcut(input, &cfg.shortcuts) {
        Some((_, q, tpl)) => search_url(tpl, q),
        None => normalize(input, cfg.search_template()),
    }
}

/// Suggestions pour le texte tapé : aller à l'adresse ou rechercher (ou le raccourci de
/// recherche tapé), puis les onglets ouverts, les favoris et l'historique, dans l'ordre et au
/// plus le nombre de lignes de la config.
pub(crate) fn suggestions(text: &str, cfg: &Config, tabs: &[Tab], active: usize, marks: &[Bookmark], history: &History, now: u64) -> Vec<Suggestion> {
    let text = text.trim();
    let mut out: Vec<Suggestion> = Vec::new();
    if text.is_empty() || !cfg.suggestions {
        return out;
    }
    let max = cfg.suggestions_max;
    let search = cfg.search_template();
    // Texte cherché dans les onglets, favoris et historique : sans le mot du raccourci.
    let mut query = text;
    if let Some((word, q, tpl)) = shortcut(text, &cfg.shortcuts) {
        let host = adblock::host(tpl).unwrap_or_default();
        let host = host.strip_prefix("www.").unwrap_or(&host);
        out.push(("search", q.into(), format!("{host} ({word})"), search_url(tpl, q)));
        query = q;
    } else {
        if is_address(text) {
            let url = normalize(text, search);
            out.push(("go", display_url(&url), String::new(), url));
        }
        // URL de recherche explicite : « lemonde.fr » peut aussi être cherché, pas seulement ouvert.
        out.push(("search", text.into(), engine_label(search), search_url(search, text)));
    }
    out.truncate(max);

    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let matches = |hay: String| words.iter().all(|w| hay.contains(w.as_str()));
    // Adresses déjà proposées : pas de doublon d'un type à l'autre.
    let mut seen: Vec<String> = Vec::new();
    for kind in cfg.suggest_order {
        let room = max.saturating_sub(out.len());
        match kind {
            "tabs" => {
                let room = room.min(cfg.suggest_tabs);
                let found: Vec<(usize, &Tab)> = tabs
                    .iter()
                    .enumerate()
                    .filter(|(i, t)| *i != active && local_page(&t.url).is_none() && !seen.contains(&t.url))
                    .filter(|(_, t)| matches(format!("{}\n{}", t.title.to_lowercase(), t.url.to_lowercase())))
                    .take(room)
                    .collect();
                for (i, t) in found {
                    seen.push(t.url.clone());
                    out.push(("tab", display_url(&t.url), t.title.clone(), i.to_string()));
                }
            }
            "bookmarks" => {
                let room = room.min(cfg.suggest_bookmarks);
                let found: Vec<&Bookmark> = marks
                    .iter()
                    .filter(|b| !seen.contains(&b.url) && matches(format!("{}\n{}", b.name.to_lowercase(), b.url.to_lowercase())))
                    .take(room)
                    .collect();
                seen.extend(found.iter().map(|b| b.url.clone()));
                out.extend(bookmark_rows(found.into_iter()));
            }
            _ => {
                let room = room.min(cfg.suggest_history);
                let found = history.search(query, room + seen.len(), now);
                let found: Vec<_> = found.into_iter().filter(|e| !seen.contains(&e.url)).take(room).collect();
                for e in found {
                    seen.push(e.url.clone());
                    out.push(("hist", display_url(&e.url), e.title.clone(), e.url.clone()));
                }
            }
        }
    }
    if !cfg.suggest_domain {
        out = out.into_iter().map(without_domain).collect();
    }
    out
}

/// suggestions-show-domain = false : noms et titres seuls, sans adresse ni domaine.
pub(crate) fn without_domain((kind, main, info, target): Suggestion) -> Suggestion {
    match kind {
        "tab" | "hist" if !info.is_empty() => (kind, info, String::new(), target),
        "tab" | "hist" | "mark" => (kind, main, String::new(), target),
        _ => (kind, main, info, target),
    }
}

/// Complétion en ligne : ce qu'il faut ajouter au texte tapé pour atteindre le domaine (ou le
/// segment d'URL) le plus visité de l'historique, sinon d'un onglet ouvert.
pub(crate) fn inline_completion(text: &str, tabs: &[Tab], history: &History, now: u64) -> Option<String> {
    let key = history::completion_key(text)?;
    let full = history.complete(text, now).or_else(|| {
        let urls = tabs.iter().filter(|t| local_page(&t.url).is_none()).map(|t| t.url.to_ascii_lowercase());
        urls.filter_map(|u| history::complete_url(&u, &key)).next()
    })?;
    full.get(key.len()..).filter(|rest| !rest.is_empty()).map(str::to_owned)
}

/// Appel `suggest(texte, lignes, complétion)` pour la barre (chaînes échappées par js_str).
pub(crate) fn suggest_js(text: &str, rows: &[Suggestion], completion: Option<&str>) -> String {
    let rows: Vec<String> = rows
        .iter()
        .map(|(kind, title, host, target)| format!("[{},{},{},{}]", js_str(kind), js_str(title), js_str(host), js_str(target)))
        .collect();
    format!("suggest({},[{}],{})", js_str(text), rows.join(","), js_str(completion.unwrap_or("")))
}

pub(crate) fn render(bar: &WebView, tabs: &[Tab], active: usize, blocker: &Blocker, temp: Option<&Temp>) {
    let join = |f: &dyn Fn(&Tab) -> String| tabs.iter().map(f).collect::<Vec<_>>().join(",");
    // La barre n'affiche jamais l'URL des pages plume:// (champ vide en saisie). Titre vide
    // pour un nouvel onglet (« Nouvel onglet »), « Réglages » en attendant celui de la page.
    let urls = join(&|t| js_str(if local_page(&t.url).is_some() { "" } else { &t.url }));
    let titles = join(&|t| {
        js_str(match local_page(&t.url) {
            Some("newtab") => "",
            Some("settings") if t.title.is_empty() => "Réglages",
            Some("history") if t.title.is_empty() => "Historique",
            _ => &t.title,
        })
    });
    let loading = join(&|t| t.loading.to_string());
    let unloaded = join(&|t| t.view.is_none().to_string());
    let excepted = join(&|t| (blocker.active() && blocker.excepted(&t.url, temp)).to_string());
    // Onglet actif vide : les suggestions s'affichent dans la page, sinon en îlot flottant.
    let blank = tabs.get(active).is_some_and(|t| is_newtab(&t.url));
    // Précédent / suivant possibles dans l'onglet actif (canGoBack/CanGoBack via wry) ; onglet
    // déchargé : non, jusqu'à son rechargement.
    let view = tabs.get(active).and_then(|t| t.view.as_ref());
    let back = view.is_some_and(|v| v.can_go_back().unwrap_or(false));
    let fwd = view.is_some_and(|v| v.can_go_forward().unwrap_or(false));
    let _ = bar.evaluate_script(&format!(
        "render([{urls}], {active}, [{titles}], [{loading}], [{unloaded}], [{excepted}], {blank}, {back}, {fwd})"
    ));
}

impl App {
    /// Appel `menu(état, clavier)` : contenu du menu ⋯ de la barre de la fenêtre `t`.
    pub(crate) fn menu_js(&self, t: usize, keyboard: bool) -> String {
        let w = &self.wins[t];
        let tab = &w.tabs[w.active];
        let blocker = &self.shared.blocker;
        let keys: Vec<String> = [
            Action::NewTab,
            Action::NewWindow,
            Action::NewPrivateWindow,
            Action::ZoomIn,
            Action::ZoomOut,
            Action::ZoomReset,
            Action::ToggleAdblockSite,
            Action::OpenSettings,
            Action::OpenHistory,
            Action::OpenDownloads,
            Action::ReloadConfig,
            Action::ToggleBookmark,
            // Ligne « Remplir un mot de passe… » du menu ⋯ : seulement si l'action existe.
            #[cfg(target_os = "macos")]
            Action::AutofillPasswords,
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            Action::CheckUpdates,
        ]
        .iter()
        .map(|a| {
            let shown = self.cfg.keybind(*a).map(|k| config::display_accel(&k.accel)).unwrap_or_default();
            format!("{}:{}", js_str(&a.name()), js_str(&shown))
        })
        .collect();
        format!(
            "menu({{keys:{{{}}},zoom:{},adblock:{},site:{},engines:[{}],search:{},history:{},theme:{},private:{},bookmarkable:{},bookmarked:{},defaultBrowser:{}}},{keyboard})",
            keys.join(","),
            (tab.zoom * 100.0).round(),
            blocker.active() && adblock::host(&tab.url).is_some(),
            !blocker.excepted(&tab.url, w.temp()),
            settings::engines_js(&self.cfg.search_url),
            js_str(&self.cfg.search),
            self.cfg.history,
            js_str(self.cfg.theme.name()),
            w.private.is_some(),
            bookmarkable(&tab.url),
            self.bookmarks.position(&tab.url).is_some(),
            settings::option_js(self.default_browser.is),
        )
    }
}
