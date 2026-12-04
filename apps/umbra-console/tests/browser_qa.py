"""Browser UI regression tests. All API responses are synthetic test fixtures.

Install playwright and a Chromium browser, or set UMBRA_QA_CHROMIUM to a
compatible local executable. No chain RPC or real workload is run.
"""
import functools
import http.server
import json
import os
from pathlib import Path
import tempfile
import threading
from playwright.sync_api import sync_playwright, expect

WEB = Path(__file__).resolve().parents[1] / "web"
VIEWS = ["overview", "tally", "compute", "network", "jobs", "evidence", "posture", "setup"]


class QuietHandler(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *_args):
        pass


def main():
    server = http.server.ThreadingHTTPServer(
        ("127.0.0.1", 0), functools.partial(QuietHandler, directory=str(WEB))
    )
    threading.Thread(target=server.serve_forever, daemon=True).start()
    url = f"http://127.0.0.1:{server.server_port}/"
    errors, writes = [], []
    fixture = {
        "time": "2026-12-04T01:00:00Z",
        "repo": {"ready": True, "cargo": True, "path": "Synthetic UI fixture", "commit": "fixture-only", "dirty": False},
        "host": {"name": "UI TEST FIXTURE", "platform": "Synthetic UI state", "driver": "Fixture only"},
        "gpus": [
            {"index": 0, "uuid": "GPU-fixture-A", "name": "UI fixture GPU A", "total": 24000, "used": 12000, "util": 68, "temp": 58, "watts": 185},
            {"index": 1, "uuid": "GPU-fixture-B", "name": "UI fixture GPU B", "total": 24000, "used": None, "util": None, "temp": None, "watts": None},
        ],
        "backend": {"label": "Not probed"}, "current": None, "history": [],
        "logs": [{"text": "fixture start"}, {"text": "synthetic verification line"}],
        "available": ["tally", "probe", "cpu-tests", "gpu-tests", "ntt", "pbs", "gavel-gpu", "tfhe-gpu"],
        "networkWrites": False,
    }
    initial_gpus = fixture["gpus"].copy()
    control = {"offline": False, "network_online": False}

    def route_api(route):
        path = route.request.url.split("/api/")[-1]
        if route.request.method == "POST":
            body = route.request.post_data_json
            writes.append((path, body))
            if path == "run":
                fixture["current"] = {"kind": body["kind"], "state": "running", "title": "Synthetic UI request",
                                      "host": "UI TEST FIXTURE", "environment": "Synthetic UI state",
                                      "gpu": body.get("gpu"), "command": "UI fixture only"}
                route.fulfill(status=202, json={"ok": True})
            elif path == "stop":
                fixture["current"]["state"] = "cancelled"
                route.fulfill(json={"stopping": True})
            else:
                route.fulfill(status=404, json={"error": "locked"})
        elif path == "session":
            route.fulfill(json={"token": "synthetic-ui-test-only"})
        elif path == "status":
            if control["offline"]:
                route.fulfill(status=503, json={"error": "synthetic unavailable"})
            else:
                route.fulfill(json=fixture)
        elif path == "preview":
            # Deliberately include a height when offline; it must not render.
            route.fulfill(json={"status": "connected" if control["network_online"] else "offline",
                                "chain": "Midnight Preview", "height": 123,
                                "finalizedHeight": 120, "finalizedHash": "fixture-hash",
                                "latencyMs": 5, "detail": "Synthetic UI fixture — no live RPC"})
        else:
            route.fulfill(status=404, json={"error": "unknown"})

    try:
        with sync_playwright() as p:
            kwargs = {"args": ["--no-sandbox"]} if os.name == "posix" else {}
            if os.environ.get("UMBRA_QA_CHROMIUM"):
                kwargs["executable_path"] = os.environ["UMBRA_QA_CHROMIUM"]
            browser = p.chromium.launch(**kwargs)
            page = browser.new_page(viewport={"width":1440,"height":960}, reduced_motion="reduce", accept_downloads=True)
            page.on("pageerror", lambda error: errors.append(str(error)))
            page.route("**/api/**", route_api)
            # Prevent any incidental external network request.
            page.route("https://**/*", lambda route: route.abort())
            page.goto(url)
            expect(page.locator("#service-label")).to_have_text("Local · online")
            expect(page.locator("#gpu-list .gpu-row")).to_have_count(2)
            expect(page.locator("#gpu-list .meter.unavailable")).to_have_count(2)
            expect(page.locator("#gpu-list [role=meter]")).to_have_count(2)
            expect(page.locator("#best-block")).to_have_text("—")
            expect(page.locator("#motion")).to_have_attribute("aria-pressed", "true")
            assert page.locator(".eclipse").evaluate("(el)=>getComputedStyle(el).animationName") == "none"
            assert page.evaluate("window.scrollY") == 0
            subnote = page.locator(".hero .subnote").bounding_box()
            footer = page.locator(".hero-footer").bounding_box()
            assert subnote["y"] + subnote["height"] <= footer["y"] + 1
            print("PASS dashboard, honest missing telemetry, initial scroll, reduced motion and nonoverlapping hero")

            for width, height in [(1440,960),(1280,800),(1024,768),(760,900),(390,844),(320,700)]:
                page.set_viewport_size({"width":width,"height":height})
                for view in VIEWS:
                    page.locator(f'.nav[data-view="{view}"]').click()
                    expect(page.locator(f"#{view}")).to_be_visible()
                    expect(page.locator(f'.nav[data-view="{view}"]')).to_have_attribute("aria-current","page")
                    dims = page.evaluate("({scroll:document.documentElement.scrollWidth, width:innerWidth})")
                    assert dims["scroll"] <= dims["width"], (view,width,dims)
                if width <= 760:
                    assert all(page.locator(".nav span").nth(i).is_visible() for i in range(len(VIEWS)))
                    assert page.locator(".motion-icon").is_visible()
                print(f"PASS all eight views at {width}×{height}, no page-level horizontal overflow")

            page.set_viewport_size({"width":1440,"height":960})
            page.goto(url+"#posture")
            expect(page.locator("#posture")).to_be_visible()
            assert page.evaluate("window.scrollY")==0
            page.locator('.nav[data-view="tally"]').click()
            expect(page.locator("#heading")).to_be_focused()
            page.go_back()
            expect(page.locator("#posture")).to_be_visible()
            print("PASS direct routes, back navigation and heading focus")
            page.locator('.nav[data-view="overview"]').click()
            page.locator("#gpu-select").select_option("GPU-fixture-A")
            page.locator("#gpu-select").focus()
            fixture["gpus"][0]["util"] = 42
            page.wait_for_function("document.querySelector('[aria-label=Utilization]')?.getAttribute('aria-valuenow') === '42'", timeout=8000)
            expect(page.locator("#gpu-select")).to_have_value("GPU-fixture-A")
            expect(page.locator("#gpu-select")).to_be_focused()
            print("PASS stable device selection/focus while telemetry changes")

            probe = page.locator('[data-run="probe"]')
            probe.click()
            expect(page.locator("#confirm-run")).to_be_disabled()
            page.locator('#confirm-dialog button[value="cancel"]').click()
            assert not writes
            probe.click()
            expect(page.locator("#confirm-copy")).to_contain_text("GPU-fixture-A")
            page.locator("#gpu-confirm").check()
            fixture["gpus"] = [initial_gpus[1]]
            expect(page.locator("#gpu-select")).to_have_value("", timeout=8000)
            page.locator("#confirm-run").click()
            expect(page.locator("#toast")).to_contain_text("GPU selection changed")
            assert not writes
            print("PASS GPU confirmation, cancel, and changed-device refusal")

            fixture["gpus"] = initial_gpus
            expect(page.locator('#gpu-select option[value="GPU-fixture-A"]')).to_have_count(1,timeout=8000)
            page.locator("#gpu-select").select_option("GPU-fixture-A")
            probe.click();page.locator("#gpu-confirm").check();page.locator("#confirm-run").click()
            expect(page.locator("#job-status")).to_have_text("running",timeout=8000)
            assert len(writes)==1 and writes[0][1]["gpu"]=="GPU-fixture-A" and writes[0][1]["confirmed"] is True
            expect(page.locator("#operation-label")).to_contain_text("running")
            expect(probe).to_be_disabled()
            page.locator("#stop-job").click()
            expect(page.locator("#job-status")).to_have_text("cancelled",timeout=8000)
            assert len(writes)==2 and writes[1][0]=="stop"
            print("PASS pinned GPU request and stop flow (synthetic API only)")

            page.locator("#log-filter").fill("verification")
            expect(page.locator("#log-count")).to_have_text("1 of 2 lines")
            expect(page.locator("#terminal")).to_have_text("synthetic verification line")
            page.locator("#log-follow").uncheck()
            page.locator("#log-filter").fill("")
            expect(page.locator("#log-count")).to_have_text("2 lines")
            print("PASS output filter and follow control")

            page.locator('.nav[data-view="network"]').click()
            control["network_online"]=True
            page.locator("#refresh-network").click()
            expect(page.locator("#net-best")).to_have_text("123")
            page.locator('.nav[data-view="overview"]').click()
            control["offline"]=True
            expect(page.locator("#service-label")).to_have_text("Local · cached",timeout=8000)
            expect(page.locator("#best-block")).to_have_text("—")
            expect(page.locator("#net-tag")).to_have_text("RPC unconfirmed")
            expect(page.locator("#gpu-count")).to_contain_text("Cached")
            expect(page.locator("#stop-job")).to_be_disabled()
            expect(probe).to_be_disabled()
            with page.expect_download() as dl:
                page.locator("#export-log-bottom").click()
            download=dl.value
            with tempfile.TemporaryDirectory() as tmp:
                dest=Path(tmp)/"cached.json";download.save_as(str(dest))
                exported=json.loads(dest.read_text())
                assert exported["snapshotFresh"] is False and len(exported["logs"])==2
            print("PASS stale local snapshot disables work and exports explicit cached metadata")
            control["offline"]=False
            expect(page.locator("#service-label")).to_have_text("Local · online",timeout=8000)
            print("PASS fresh status recovery")

            page.locator('.nav[data-view="tally"]').click()
            page.locator('[data-mode="preview"]').click()
            expect(page.locator("#tally-mode")).to_contain_text("WRITE LOCKED")
            assert page.locator("#preview-tally").is_visible() and not page.locator("#local-tally").is_visible()
            page.locator('[data-mode="local"]').click()
            expect(page.locator('[data-mode="local"]')).to_have_attribute("aria-pressed","true")
            assert len(writes)==2
            print("PASS Preview mode stays write-locked")

            page.locator('.nav[data-view="network"]').click()
            control["network_online"]=True
            page.locator("#refresh-network").click()
            expect(page.locator("#net-best")).to_have_text("123")
            control["network_online"]=False
            page.locator("#refresh-network").click()
            expect(page.locator("#net-best")).to_have_text("—")
            expect(page.locator("#net-final")).to_have_text("—")
            print("PASS live/offline Preview state clears unconfirmed headers")

            page.emulate_media(reduced_motion="no-preference")
            expect(page.locator("#motion")).to_have_attribute("aria-pressed","false")
            page.locator("#motion").click()
            expect(page.locator("#motion")).to_have_attribute("aria-pressed","true")
            assert page.locator("body").evaluate("el=>el.classList.contains('motion-paused')")
            page.locator('.nav[data-view="overview"]').click()
            assert page.locator("#overview").evaluate("el=>getComputedStyle(el).animationName")=="none"
            assert not errors, errors
            assert all(path in ("run","stop") for path, _ in writes)
            print("PASS motion pause and no JavaScript errors or chain writes")
            browser.close()
    finally:
        server.shutdown();server.server_close()


if __name__ == "__main__":
    main()
