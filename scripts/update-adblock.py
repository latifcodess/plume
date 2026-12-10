#!/usr/bin/env python3
"""Régénère src/adblock-rules.json à partir d'EasyList et EasyPrivacy.

Convertit les filtres réseau Adblock Plus au format « content blocker » de WebKit
(WKContentRuleList). Python 3 seul, sans dépendance.

    python3 scripts/update-adblock.py            # télécharge les listes
    python3 scripts/update-adblock.py a.txt b.txt  # ou convertit des fichiers locaux

Limites volontaires : seuls les filtres réseau sont convertis (pas le masquage
d'éléments « ## »), et un filtre dont une option n'a pas d'équivalent WebKit
($redirect, $csp, $popup, regex /.../, etc.) est ignoré plutôt que mal traduit.
"""

import json
import re
import sys
import urllib.request
from pathlib import Path

SOURCES = [
    "https://easylist.to/easylist/easylist.txt",
    "https://easylist.to/easylist/easyprivacy.txt",
]
OUT = Path(__file__).resolve().parent.parent / "src" / "adblock-rules.json"
MAX_RULES = 150_000  # limite de WebKit par WKContentRuleList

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
            return {"trigger": dict(sorted(trigger.items())), "action": {"type": "ignore-previous-rules"}}, "allow"

    if pattern.strip("*|^") == "" and not ("if-domain" in trigger and exception):
        raise Skip  # filtre vide : bloquerait tout
    trigger["url-filter"] = to_regex(pattern)
    action = {"type": "ignore-previous-rules" if exception else "block"}
    kind = "allow" if exception else ("important" if important else "block")
    return {"trigger": dict(sorted(trigger.items())), "action": action}, kind


def main():
    texts = [Path(p).read_text(encoding="utf-8") for p in sys.argv[1:]] or [
        urllib.request.urlopen(url, timeout=60).read().decode("utf-8") for url in SOURCES
    ]
    versions, out, seen, skipped = [], {"block": [], "allow": [], "important": []}, set(), 0
    for text in texts:
        for raw in text.splitlines():
            line = raw.strip()
            if line.startswith("! Version:") or line.startswith("! Title:"):
                versions.append(line[2:])
            if not line or line[0] in "![" or "#" in line:
                continue  # commentaires, en-têtes, masquage d'éléments
            try:
                rule, kind = convert(line)
            except Skip:
                skipped += 1
                continue
            key = json.dumps(rule, sort_keys=True)
            if key not in seen:
                seen.add(key)
                out[kind].append(rule)

    # Ordre WebKit : une règle ignore-previous-rules n'annule que celles qui la précèdent ;
    # les blocages $important viennent donc après les exceptions.
    rules = out["block"] + out["allow"] + out["important"]
    if len(rules) > MAX_RULES:
        sys.exit(f"{len(rules)} règles : au-delà de la limite WebKit de {MAX_RULES}")
    OUT.write_text(json.dumps(rules, separators=(",", ":")) + "\n", encoding="ascii")
    print(" | ".join(versions))
    print(
        f"{len(rules)} règles ({len(out['block'])} blocages, {len(out['allow'])} exceptions, "
        f"{len(out['important'])} importantes), {skipped} filtres ignorés → {OUT} "
        f"({OUT.stat().st_size // 1024} Kio)"
    )


if __name__ == "__main__":
    main()
