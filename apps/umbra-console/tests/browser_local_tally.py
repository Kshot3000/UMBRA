"""Opt-in real local CPU tally through the browser and loopback service.

No chain or CUDA operation: Preview status is explicitly stubbed offline
to avoid an external RPC request, but the local runner and tally are real.
Requires the workspace Cargo toolchain and Playwright Chromium.
"""
import os
from pathlib import Path
import sys
import threading
from unittest.mock import patch

from playwright.sync_api import sync_playwright, expect

APP = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(APP))
import server


def main():
    console = server.Console(APP.parents[1])
    if not console.ready or not console.cargo:
        raise RuntimeError("real workspace and Cargo are required for this test")
    http = server.http.server.ThreadingHTTPServer(("127.0.0.1", 0), server.handler_for(console))
    with patch.object(server, "preview_status", return_value={
        "status": "offline", "detail": "Offline test; Preview RPC is intentionally not queried."
    }):
        threading.Thread(target=http.serve_forever, daemon=True).start()
        try:
            with sync_playwright() as p:
                kwargs = {"args": ["--no-sandbox"]} if os.name == "posix" else {}
                if os.environ.get("UMBRA_QA_CHROMIUM"):
                    kwargs["executable_path"] = os.environ["UMBRA_QA_CHROMIUM"]
                browser = p.chromium.launch(**kwargs)
                page = browser.new_page(viewport={"width": 1440, "height": 960}, reduced_motion="reduce")
                page.route("https://**/*", lambda route: route.abort())
                errors = []
                page.on("pageerror", lambda error: errors.append(str(error)))
                page.goto(f"http://127.0.0.1:{http.server_port}/")
                expect(page.locator("#service-label")).to_have_text("Local · online")
                page.locator('.nav[data-view="tally"]').click()
                page.locator('#local-tally [data-run="tally"]').click()
                expect(page.locator("#tally-result")).to_have_text("397", timeout=180_000)
                expect(page.locator("#tally-output")).to_contain_text("Local fixture verified")
                expect(page.locator("#attestation-text")).to_contain_text("attestation-not-a-proof")
                expect(page.locator("#job-status")).to_have_text("passed")
                expect(page.locator("#net-tag")).to_have_text("RPC unavailable")
                assert not errors, errors
                assert console.current["verified"] and console.current["total"] == 397
                assert console.current["gpu"] is None
                print("PASS real local CPU tally via browser/loopback: 397, verified, attestation-not-a-proof")
                browser.close()
        finally:
            if console.current and console.current["state"] == "running":
                console.stop()
            http.shutdown()
            http.server_close()


if __name__ == "__main__":
    main()
