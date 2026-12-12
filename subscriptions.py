"""One-shot HTTPS subscription import; never follow links inside a feed."""
import base64
import re
from urllib.parse import urlsplit
from urllib.request import HTTPRedirectHandler, Request, build_opener

from profile_import import clipboard_links

LIMIT = 2 * 1024 * 1024


def subscription_url(text):
    value = text.strip()
    markdown = re.fullmatch(r"\[[^\]\n]+\]\((https://[^\s]+)\)", value)
    if markdown:
        value = markdown[1]
    try:
        url = urlsplit(value)
        if (url.scheme == "https" and url.hostname and not url.username and not url.password
                and not any(c.isspace() or ord(c) < 32 for c in value)):
            _ = url.port
            return value
    except ValueError:
        pass
    return None


class SecureRedirect(HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        if not subscription_url(newurl):
            raise ValueError("Unsafe subscription redirect")
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def decode_feed(raw):
    if len(raw) > LIMIT:
        raise ValueError("Subscription too large")
    text = raw.decode("utf-8-sig")
    links = clipboard_links(text)
    if not links:
        encoded = "".join(text.split()).encode("ascii")
        decoded = base64.b64decode(encoded + b"=" * (-len(encoded) % 4), altchars=b"-_", validate=True)
        links = clipboard_links(decoded.decode("utf-8-sig"))
    if not 1 <= len(links) <= 1000:
        raise ValueError("No supported profiles or too many profiles")
    return links


def fetch(url):
    if not subscription_url(url):
        raise ValueError("Expected HTTPS")
    req = Request(url, headers={"User-Agent": "V2Path/3.5.0", "Accept": "text/plain, */*"})
    with build_opener(SecureRedirect()).open(req, timeout=15) as response:
        return decode_feed(response.read(LIMIT + 1))
