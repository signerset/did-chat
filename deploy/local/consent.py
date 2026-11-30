"""Consent checks for the pinned MAS feasibility fixture (query-mode callback)."""
from html.parser import HTMLParser
import re
from urllib.parse import parse_qs, urlsplit

CALLBACK = "http://127.0.0.1:8877/cb"
ULID = r"[0-7][0-9A-HJKMNP-TV-Z]{25}"


def login_grant(location, mas, cached=False):
    url = urlsplit(location)
    if url.scheme + "://" + url.netloc != mas or url.fragment:
        raise ValueError("unexpected MAS authorization response")
    query = parse_qs(url.query, keep_blank_values=True)
    if url.path == "/login" and set(query) == {"kind", "id"} and query.get("kind") == ["continue_authorization_grant"]:
        ids = query.get("id", [])
        if len(ids) == 1 and re.fullmatch(ULID, ids[0]):
            return ids[0]
    # Only the retained-cookie server test permits skipping provider authentication.
    if cached and not url.query and re.fullmatch("/consent/" + ULID, url.path):
        return url.path.rsplit("/", 1)[1]
    raise ValueError("MAS did not identify the authorization grant")


class Consent(HTMLParser):
    def __init__(self):
        super().__init__()
        self.in_form = False
        self.approval = False
        self.forms = 0
        self.buttons = 0
        self.tokens = []
        self.links = []

    def handle_starttag(self, tag, attrs):
        fields = dict(attrs)
        if tag == "base" or "form" in fields or "formaction" in fields or "formmethod" in fields:
            raise ValueError("unexpected form routing")
        if tag == "form":
            if self.in_form:
                raise ValueError("nested form")
            self.in_form = True
            self.approval = ("cpd-form-root" in fields.get("class", "").split()
                             and "action" not in fields and fields.get("method", "").lower() == "post")
            self.forms += self.approval
        if self.approval:
            if len(fields) != len(attrs):
                raise ValueError("ambiguous form attributes")
            if tag == "input" and fields.get("type") == "hidden" and fields.get("name") == "csrf":
                self.tokens.append(fields.get("value"))
            elif tag == "button" and fields.get("type", "submit") == "submit" and not fields.get("name") and not fields.get("value") and "disabled" not in fields:
                self.buttons += 1
            elif tag in ("input", "button", "select", "textarea"):
                raise ValueError("unexpected consent field")
        if tag == "a":
            self.links.append(fields.get("href", ""))

    def handle_endtag(self, tag):
        if tag == "form":
            self.in_form = self.approval = False


def approval(html, page, mas, grant, state, callback=CALLBACK):
    if page != mas + "/consent/" + grant or not re.fullmatch(ULID, grant):
        raise ValueError("consent belongs to a different grant")
    form = Consent()
    form.feed(html)
    form.close()
    if form.in_form or form.forms != 1 or form.buttons != 1 or len(form.tokens) != 1 or not form.tokens[0]:
        raise ValueError(f"unrecognized MAS consent form (forms={form.forms}, submit={form.buttons}, csrf_fields={len(form.tokens)})")
    callbacks = [urlsplit(link) for link in form.links if link.split("?")[0] == callback]
    if len(callbacks) != 1 or callbacks[0].fragment or parse_qs(
            callbacks[0].query, keep_blank_values=True) != {"error": ["access_denied"], "state": [state]}:
        raise ValueError("consent callback does not match the pending login")
    return {"csrf": form.tokens[0]}
