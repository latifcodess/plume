#!/usr/bin/env python3
"""Régénère src/adblock/*.json à partir d'EasyList, EasyPrivacy et Liste FR.

Convertit les filtres Adblock Plus au format « content blocker » de WebKit
(WKContentRuleList). Python 3 seul, sans dépendance.

    python3 scripts/update-adblock.py            # télécharge les listes
    python3 scripts/update-adblock.py a.txt b.txt  # ou convertit des fichiers locaux

Deux familles de listes, chacune sous la limite WebKit de 150 000 règles :
- network*.json : filtres réseau (blocage de requêtes) ;
- cosmetic*.json : masquage d'éléments (« ## »), action css-display-none.

Un filtre sans équivalent WebKit fiable ($redirect, $csp, $popup, regex /.../,
syntaxe étendue :-abp-has, #?#, ##+js…) est ignoré plutôt que mal traduit.
"""

import json
import re
import sys
import urllib.request
from pathlib import Path

SOURCES = [
    "https://easylist.to/easylist/easylist.txt",
    "https://easylist.to/easylist/easyprivacy.txt",
    "https://easylist-downloads.adblockplus.org/liste_fr.txt",
]
OUT_DIR = Path(__file__).resolve().parent.parent / "src" / "adblock"
MAX_RULES = 150_000  # limite de WebKit par WKContentRuleList
BATCH = 250  # sélecteurs génériques par règle css-display-none

# Syntaxe étendue (Adblock Plus, AdGuard, uBlock) : WebKit ne la comprend pas.
EXTENDED_CSS = re.compile(
    r":-abp-|:has-text|:contains|:xpath|:matches-|:upward|:remove|:style|:watch-attr|"
    r":min-text|:others|:if\b|:if-not|\[-ext-|:nth-ancestor|:has\("
)
COSMETIC_HIDE_OPTS = {"generichide", "ghide", "elemhide", "ehide", "specifichide", "shide"}

ALL_TYPES = ["document", "image", "style-sheet", "script", "font", "raw", "svg-document", "media"]
TYPE_MAP = {
    "script": ["script"],
    "image": ["image", "svg-document"],
    "stylesheet": ["style-sheet"],
    "font": ["font"],
    "media": ["media"],
    "xmlhttprequest": ["raw"],
    "websocket": ["raw"],
    "ping": ["raw"],
    "other": ["raw"],
    "subdocument": ["document"],
    "document": ["document"],
}
SEPARATOR = "[^-a-zA-Z0-9_.%]"  # « ^ » d'Adblock Plus
DOMAIN_PREFIX = "^[^:]+://+([^:/]+\\.)?"  # « || » d'Adblock Plus
DOMAIN_RE = re.compile(r"^[a-z0-9.-]+$")


class Skip(Exception):
    """Filtre sans équivalent fiable dans WebKit."""


def to_regex(pattern):
    if pattern.startswith("||"):
        out, pattern = DOMAIN_PREFIX, pattern[2:]
    elif pattern.startswith("|"):
        out, pattern = "^", pattern[1:]
    else:
        out = ""
    end = ""
    if pattern.endswith("|"):
        end, pattern = "$", pattern[:-1]
    for c in pattern:
        if c == "*":
            out += ".*"
        elif c == "^":
            out += SEPARATOR
        elif c in ".+?()[]{}|\\$":
            out += "\\" + c
        else:
            out += c
    return out + end


def domains(value):
    """« a.com|~b.com » → (si, sauf) au format WebKit (« *a.com » couvre les sous-domaines)."""
    yes, no = [], []
    for d in value.split("|"):
        neg = d.startswith("~")
        d = d.lstrip("~").lower()
        try:
            d = d.encode("idna").decode("ascii")
        except UnicodeError:
            raise Skip
        if not DOMAIN_RE.match(d) or d.endswith("."):
            raise Skip  # ex. « example.* »
        (no if neg else yes).append("*" + d)
    return yes, no


def convert(line):
    """Une ligne de filtre → (règle WebKit, catégorie) ; lève Skip sinon."""
    exception = line.startswith("@@")
    if exception:
        line = line[2:]
    pattern, _, opts = line.rpartition("$") if "$" in line else (line, "", "")
    if pattern.startswith("/") and pattern.endswith("/") and len(pattern) > 1:
        raise Skip  # regex Adblock Plus : syntaxe trop différente de celle de WebKit
    if not pattern.isascii():
        raise Skip

    names = {o.partition("=")[0] for o in filter(None, opts.split(","))}
    if exception and names & COSMETIC_HIDE_OPTS:
        # @@||site^$generichide / $elemhide : désactive le masquage (liste cosmétique).
        host = pattern.removeprefix("||").rstrip("^/|")
        if not pattern.startswith("||") or not DOMAIN_RE.match(host) or names - COSMETIC_HIDE_OPTS:
            raise Skip
        kind = "elemhide" if names & {"elemhide", "ehide"} else "generichide"
        if names & {"specifichide", "shide"} and kind == "generichide" and names <= {"specifichide", "shide"}:
            raise Skip  # specifichide seul : non exprimable sans couper aussi le générique
        return {"trigger": {"if-domain": ["*" + host], "url-filter": ".*"}, "action": {"type": "ignore-previous-rules"}}, kind

    trigger, types, not_types, important, whole_doc = {}, set(), set(), False, False
    for opt in filter(None, opts.split(",")):
        name, _, value = opt.partition("=")
        neg = name.startswith("~")
        name = name.lstrip("~")
        if name in ("third-party", "3p"):
            trigger["load-type"] = ["first-party" if neg else "third-party"]
        elif name in ("first-party", "1p"):
            trigger["load-type"] = ["third-party" if neg else "first-party"]
        elif name == "domain" and not neg:
            yes, no = domains(value)
            if yes:
                trigger["if-domain"] = yes  # WebKit interdit if-domain + unless-domain
            elif no:
                trigger["unless-domain"] = no
        elif name == "match-case" and not neg:
            trigger["url-filter-is-case-sensitive"] = True
        elif name == "important" and not neg:
            important = True
        elif name in TYPE_MAP:
            (not_types if neg else types).update(TYPE_MAP[name])
            whole_doc |= name == "document" and not neg
        else:
            raise Skip  # popup, redirect, csp, generichide, object…

    if not_types:
        types = (types or set(ALL_TYPES)) - not_types
        if not types:
            raise Skip
    if types:
        trigger["resource-type"] = sorted(types)

    # @@||site^$document : désactive tout le blocage sur ce site.
    if exception and whole_doc and types == {"document"} and pattern.startswith("||"):
        host = pattern[2:].rstrip("^/|")
        if DOMAIN_RE.match(host):
            trigger.pop("resource-type")
            trigger["url-filter"] = ".*"
            trigger["if-domain"] = ["*" + host]
            trigger.pop("unless-domain", None)
            return {"trigger": dict(sorted(trigger.items())), "action": {"type": "ignore-previous-rules"}}, "allow-site"

    if pattern.strip("*|^") == "" and not ("if-domain" in trigger and exception):
        raise Skip  # filtre vide : bloquerait tout
    trigger["url-filter"] = to_regex(pattern)
    action = {"type": "ignore-previous-rules" if exception else "block"}
    kind = "allow" if exception else ("important" if important else "block")
    return {"trigger": dict(sorted(trigger.items())), "action": action}, kind


def cosmetic_domains(value):
    """« a.com,~b.a.com » → (positifs, négatifs) en domaines bruts ; lève Skip si inexprimable."""
    yes, no = set(), set()
    for d in filter(None, value.split(",")):
        neg = d.startswith("~")
        d = d.lstrip("~").lower()
        try:
            d = d.encode("idna").decode("ascii")
        except UnicodeError:
            raise Skip
        if not DOMAIN_RE.match(d) or d.endswith(".") or "." not in d:
            raise Skip  # ex. « example.* »
        (no if neg else yes).add(d)
    return yes, no


def parse_cosmetic(line):
    """Ligne « domaines##sélecteur » ou « domaines#@#sélecteur » → (exception, domaines, sélecteur)."""
    for sep, exception in (("#@#", True), ("##", False)):
        domains, found, selector = line.partition(sep)
        if found:
            break
    selector = selector.strip()
    if (
        not selector
        or selector.startswith("+js")
        or "#" in domains  # #?#, #$#, #%#…
        or EXTENDED_CSS.search(selector)
        or not selector.isascii()
        or any(c in selector for c in "{}\\")
    ):
        raise Skip
    return exception, domains, selector


def covered(host, domains):
    """host est l'un des domaines ou l'un de leurs sous-domaines."""
    return any(host == d or host.endswith("." + d) for d in domains)


def build_cosmetic(hides, exceptions, site_rules, stats):
    """Règles css-display-none, dans l'ordre exigé par ignore-previous-rules."""
    generic, unless, specific = [], [], {}
    for yes, no, selector in hides:
        exc = exceptions.get(selector, set())
        if "" in exc:
            stats["exceptions gérées"] += 1  # « #@#sélecteur » : sélecteur désactivé partout
            continue
        if yes and no:
            stats["domaines mixtes (ignorés)"] += 1
            continue
        if yes:
            kept = yes - exc
            if any(covered(e, kept) for e in exc):
                stats["exceptions non exprimables (ignorées)"] += 1
                continue
            if kept != yes:
                stats["exceptions gérées"] += 1
            if kept:
                specific.setdefault(frozenset(kept), []).append(selector)
            continue
        if no or exc:
            if exc:
                stats["exceptions gérées"] += 1
            unless.append((sorted(no | exc), selector))
        else:
            generic.append(selector)

    rules = []
    generic = sorted(set(generic))
    for i in range(0, len(generic), BATCH):
        rules.append({"trigger": {"url-filter": ".*"}, "action": {"type": "css-display-none", "selector": ", ".join(generic[i : i + BATCH])}})
    for no, selector in sorted(set((tuple(n), s) for n, s in unless)):
        rules.append({"trigger": {"unless-domain": ["*" + d for d in no], "url-filter": ".*"}, "action": {"type": "css-display-none", "selector": selector}})
    stats["sélecteurs génériques"] = len(generic) + len(unless)
    # $generichide : annule ce qui précède (le générique), pas le spécifique qui suit.
    rules += site_rules["generichide"]
    for domains in sorted(specific, key=sorted):
        selectors = sorted(set(specific[domains]))
        stats["sélecteurs spécifiques"] += len(selectors)
        for i in range(0, len(selectors), BATCH):
            trigger = {"if-domain": ["*" + d for d in sorted(domains)], "url-filter": ".*"}
            rules.append({"trigger": trigger, "action": {"type": "css-display-none", "selector": ", ".join(selectors[i : i + BATCH])}})
    # $elemhide et $document : plus aucun masquage sur ces sites.
    rules += site_rules["elemhide"]
    return rules


def chunks(name, head, tail):
    """Découpe en listes de MAX_RULES : `tail` (exceptions) est répété dans chaque liste,
    après les règles qu'il doit annuler."""
    size = MAX_RULES - len(tail)
    parts = [head[i : i + size] for i in range(0, len(head), size)] or [[]]
    return {(name if i == 0 else f"{name}-{i + 1}"): part + tail for i, part in enumerate(parts)}


def main():
    texts = [Path(p).read_text(encoding="utf-8") for p in sys.argv[1:]] or [
        urllib.request.urlopen(url, timeout=60).read().decode("utf-8") for url in SOURCES
    ]
    versions, seen = [], set()
    net = {"block": [], "allow": [], "important": []}
    site_rules = {"generichide": [], "elemhide": []}
    hides, exceptions = [], {}
    stats = {k: 0 for k in [
        "filtres réseau ignorés", "cosmétiques ignorés (syntaxe étendue ou non standard)",
        "exceptions gérées", "exceptions non exprimables (ignorées)", "domaines mixtes (ignorés)",
        "sélecteurs génériques", "sélecteurs spécifiques",
    ]}
    for text in texts:
        for raw in text.splitlines():
            line = raw.strip()
            if line.startswith("! Version:") or line.startswith("! Title:"):
                versions.append(line[2:])
            if not line or line[0] in "![":
                continue
            if "##" in line or "#@#" in line or "#?#" in line or "#$#" in line or "#%#" in line:
                try:
                    exception, domains, selector = parse_cosmetic(line)
                    yes, no = cosmetic_domains(domains)
                except Skip:
                    stats["cosmétiques ignorés (syntaxe étendue ou non standard)"] += 1
                    continue
                if exception:
                    if no:
                        stats["exceptions non exprimables (ignorées)"] += 1
                    else:
                        exceptions.setdefault(selector, set()).update(yes or {""})
                else:
                    hides.append((yes, no, selector))
                continue
            if "#" in line:
                continue  # URL avec fragment : rare, ignoré
            try:
                rule, kind = convert(line)
            except Skip:
                stats["filtres réseau ignorés"] += 1
                continue
            key = json.dumps(rule, sort_keys=True)
            if key in seen:
                continue
            seen.add(key)
            if kind == "allow-site":
                net["allow"].append(rule)
                site_rules["elemhide"].append(rule)  # $document coupe aussi le masquage
            elif kind in site_rules:
                site_rules[kind].append(rule)
            else:
                net[kind].append(rule)

    # Ordre WebKit : une règle ignore-previous-rules n'annule que celles qui la précèdent
    # dans la même liste ; les blocages $important viennent donc après les exceptions.
    lists = chunks("network", net["block"], net["allow"] + net["important"])
    cosmetic = build_cosmetic(hides, exceptions, site_rules, stats)
    if len(cosmetic) > MAX_RULES:
        sys.exit(f"{len(cosmetic)} règles cosmétiques : au-delà de la limite WebKit de {MAX_RULES}")
    lists["cosmetic"] = cosmetic

    OUT_DIR.mkdir(parents=True, exist_ok=True)
    for old in OUT_DIR.glob("*.json"):
        old.unlink()
    print(" | ".join(versions))
    for name, rules in lists.items():
        path = OUT_DIR / f"{name}.json"
        path.write_text(json.dumps(rules, separators=(",", ":")) + "\n", encoding="ascii")
        print(f"{path.relative_to(OUT_DIR.parent.parent)} : {len(rules)} règles ({path.stat().st_size // 1024} Kio)")
    print(
        f"réseau : {len(net['block'])} blocages, {len(net['allow'])} exceptions, "
        f"{len(net['important'])} importantes"
    )
    for k, v in stats.items():
        print(f"{k} : {v}")


if __name__ == "__main__":
    main()
