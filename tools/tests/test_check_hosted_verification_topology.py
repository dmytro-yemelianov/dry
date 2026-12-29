from __future__ import annotations

import importlib.util
from pathlib import Path
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[2]
CHECKER = ROOT / "tools" / "check_hosted_verification_topology.py"
SPEC = importlib.util.spec_from_file_location("check_hosted_verification_topology", CHECKER)
assert SPEC is not None and SPEC.loader is not None
checker = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(checker)


class HostedVerificationTopologyTests(unittest.TestCase):
    def test_normalizes_supported_pages_function_variants(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            functions = Path(directory) / "functions"
            cases = {
                "api/verify.ts": "/api/verify",
                "api/verify.js": "/api/verify",
                "api/verify/index.ts": "/api/verify",
                "api/mcp/index.js": "/api/mcp",
                "api/machines.tsx": "/api/machines",
            }
            for relative, expected in cases.items():
                source = functions / relative
                source.parent.mkdir(parents=True, exist_ok=True)
                source.touch()
                with self.subTest(relative=relative):
                    self.assertEqual(checker.pages_function_route(functions, source), expected)

    def test_ignores_unsupported_and_outside_files(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            functions = root / "functions"
            unsupported = functions / "api" / "verify.md"
            outside = root / "verify.ts"
            unsupported.parent.mkdir(parents=True)
            unsupported.touch()
            outside.touch()
            self.assertIsNone(checker.pages_function_route(functions, unsupported))
            self.assertIsNone(checker.pages_function_route(functions, outside))

    def test_rejects_file_and_directory_index_forms(self) -> None:
        for relative in ("api/verify.js", "api/verify/index.ts", "api/mcp.tsx", "api/mcp/index.jsx"):
            with self.subTest(relative=relative), tempfile.TemporaryDirectory() as directory:
                functions = Path(directory) / "functions"
                source = functions / relative
                source.parent.mkdir(parents=True, exist_ok=True)
                source.touch()
                with self.assertRaisesRegex(AssertionError, "retired hosted-verification ingress"):
                    checker.forbid_retired_pages_routes(functions)

    def test_finds_every_way_to_fetch_an_unpublished_package(self) -> None:
        for text in (
            "npx -y @dry/mcp", "yarn dlx @dry/mcp", "pnpm dlx @dry/mcp", "yarn add @dry/sdk",
            "pnpm add @dry/sdk", "bunx @dry/mcp", "bun add @dry/sdk", "npm exec @dry/mcp",
            "npm install @dry/sdk", "npm -g install @dry/mcp", "npm x @dry/mcp", "yarn global add @dry/mcp",
            "npm install \\\n  @dry/sdk", '"command": "pnpm",\n  "args": ["dlx", "@dry/mcp"]',
            '"command": "yarn", "args": ["dlx", "@dry/mcp"]', '"command": "npx",\n  "args": ["-y", "@dry/mcp"]',
        ):
            with self.subTest(text=text):
                self.assertIsNotNone(checker.UNPUBLISHED_FETCH.search(text))
        self.assertIsNone(checker.UNPUBLISHED_FETCH.search("cd sdk/mcp && npm ci && npm run build"))

    def test_scans_the_root_page_integrations_and_examples(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            for relative in ("index.html", "integrations/x/README.md", "examples/y.md"):
                page = Path(directory) / relative
                page.parent.mkdir(parents=True, exist_ok=True)
                page.write_text("bunx @dry/mcp", encoding="utf-8")
                with self.subTest(relative=relative), self.assertRaisesRegex(AssertionError, "unpublished"):
                    checker.forbid_unpublished_fetch(Path(directory))
                page.unlink()


if __name__ == "__main__":
    unittest.main()
