#!/usr/bin/env python3
"""Fail if a second public hosted-verification ingress reappears.

ADR 0003 permits one public job API in ``services/cloud`` and one private native
verifier in ``containers/verify-runner``. Pages may serve catalog helpers, but
must not implement verification directly or advertise the retired hosted MCP
stub. This source gate cannot withdraw historical Pages deployments; that is an
explicit owner-side launch blocker checked by ``check_pages_exposure.sh``.
"""

from __future__ import annotations

import re
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
PAGES_FUNCTION_EXTENSIONS = {".js", ".jsx", ".ts", ".tsx"}
RETIRED_PAGES_ROUTES = {"/api/mcp", "/api/verify"}


def require(path: str, needle: str) -> None:
    text = (ROOT / path).read_text(encoding="utf-8")
    assert needle in text, f"{path} is missing required topology marker: {needle!r}"


def forbid_file(path: str) -> None:
    assert not (ROOT / path).exists(), f"retired hosted-verification ingress returned: {path}"


def forbid_text(path: str, needle: str) -> None:
    text = (ROOT / path).read_text(encoding="utf-8")
    assert needle not in text, f"{path} advertises retired hosted surface: {needle!r}"


def pages_function_route(functions_root: Path, source: Path) -> str | None:
    """Return the Pages route produced by a supported source file."""
    try:
        relative = source.relative_to(functions_root)
    except ValueError:
        return None
    if source.suffix not in PAGES_FUNCTION_EXTENSIONS:
        return None

    parts = list(relative.with_suffix("").parts)
    if parts and parts[-1] == "index":
        parts.pop()
    return "/" + "/".join(parts)


def forbid_retired_pages_routes(functions_root: Path) -> None:
    for source in functions_root.rglob("*"):
        if not source.is_file():
            continue
        route = pages_function_route(functions_root, source)
        assert route not in RETIRED_PAGES_ROUTES, (
            f"retired hosted-verification ingress returned: "
            f"functions/{source.relative_to(functions_root)} "
            f"resolves to {route}"
        )


def main() -> None:
    require("services/cloud/src/index.ts", 'url.pathname === "/v1/jobs/verify"')
    require("services/cloud/src/index.ts", 'request.method !== "POST"')
    require("services/cloud/src/index.ts", "handlePostVerifyJob")

    forbid_retired_pages_routes(ROOT / "functions")

    for retired in ("deploy/cloudflare/src/index.ts",):
        forbid_file(retired)

    for surface in (
        "web/api.html",
        "web/src/components/RightInspector/ApiPortal.tsx",
        "scripts/build_site.sh",
    ):
        forbid_text(surface, "/api/verify")
        forbid_text(surface, "https://drymachina.com/api/mcp")

    for surface in (
        "web/api.html",
        "web/src/components/RightInspector/ApiPortal.tsx",
        "docs/18-cloudflare-publishing.md",
        "CHANGELOG.md",
    ):
        forbid_text(surface, "@drymachina/mcp")

    require("web/api.html", "sdk/mcp/dist/index.js")
    require("web/src/components/RightInspector/ApiPortal.tsx", "sdk/mcp/dist/index.js")

    # The @dry/ packages are not published to npm, so no page may offer to fetch one from there.
    fetch = re.compile(r"""(npx|npm (install|i|add))[^\n]*@dry/|"npx"[^}]*@dry/""")
    for page in [*ROOT.glob("*.md"), *ROOT.glob("docs/**/*.md"), *ROOT.glob("sdk/*/*.md"), *ROOT.glob("py/*.md"),
                 *ROOT.glob("web/*.html"), *ROOT.glob("web/src/**/*.tsx")]:
        parts = page.relative_to(ROOT).parts
        if "node_modules" in parts or "superpowers" in parts or page.name == "CHANGELOG.md":
            continue
        found = fetch.search(page.read_text(encoding="utf-8"))
        assert not found, f"{page.relative_to(ROOT)} offers an unpublished package: {found.group(0)!r}"

    archived = (ROOT / "crates/cloud/src/lib.rs").read_text(encoding="utf-8")
    assert '"/spike/verify"' in archived, "archived Worker spike route is missing"
    assert 'path() == "/verify"' not in archived, "archived Worker regained product /verify"

    print("hosted verification topology: one async public ingress, one private native verifier")


if __name__ == "__main__":
    main()
