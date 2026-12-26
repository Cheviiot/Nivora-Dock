"""End-to-end test of automatic desktop access and restricted session broker."""
import os
import subprocess
from urllib.parse import urlparse
from playwright.sync_api import sync_playwright

base = os.environ.get("WEB_URL", "http://127.0.0.1:14102")
headers = {"Origin": base, "X-Desktop-Request": "1"}
with sync_playwright() as playwright:
    browser = playwright.chromium.launch(headless=True)
    page = browser.new_page(viewport={"width": 1440, "height": 1000})
    # Simulate a temporarily unavailable broker on first launch.
    page.route("**/api/session", lambda route: route.fulfill(status=503), times=1)
    page.goto(base)
    page.locator("#handle").wait_for(state="visible", timeout=90_000)
    assert page.locator("input").count() == 0
    canvas = page.locator("iron-remote-desktop").locator("canvas")
    canvas.wait_for(state="visible")
    assert canvas.evaluate("(c) => c.width > 640 && c.height > 480")
    page.wait_for_timeout(1500)
    page.screenshot(path=os.environ.get("SCREENSHOT", "ubuntu-smoke.png"))
    if os.environ.get("TEST_TUNER"):
        with open("tests/check_tuner.py", "rb") as script:
            subprocess.run(["docker", "compose", "-f", "compose.iron.yml", "exec", "-T",
                            "-u", "desktop", "desktop", "python3", "-"], stdin=script, check=True)
    for width, height in [(1440, 1000), (360, 800), (800, 360), (1280, 720)]:
        page.set_viewport_size({"width": width, "height": height})
        page.wait_for_function("""() => {
            const canvas = document.querySelector('iron-remote-desktop')?.shadowRoot?.querySelector('canvas');
            if (!canvas) return false;
            const rect = canvas.getBoundingClientRect();
            return Math.abs(canvas.width / canvas.height - innerWidth / innerHeight) < 0.03
                && rect.width >= innerWidth * 0.97 && rect.height >= innerHeight * 0.97;
        }""", timeout=20000)
        page.wait_for_timeout(500)
        page.locator("#toggle").click()
        for button in page.locator("#tools button").all():
            box = button.bounding_box()
            assert box and box["x"] >= 0 and box["x"] + box["width"] <= width
            assert box["y"] >= 0 and box["y"] + box["height"] <= height
        page.screenshot(path=f"ubuntu-smoke-{width}.png")
        view = canvas.bounding_box()
        assert view and view["x"] >= -1 and view["y"] >= -1, view
        assert view["x"] + view["width"] <= width + 1, view
        assert view["y"] + view["height"] <= height + 1, view
        page.locator("#rdp").focus()
        page.keyboard.press("Escape")
        assert page.locator("#tools").is_hidden()
    page.locator("#toggle").click()
    with page.expect_download() as result:
        page.locator("#rdp").click()
    profile = result.value.path().read_text(encoding="utf-16")
    assert f"full address:s:{urlparse(base).hostname}:14389" in profile
    assert "username:s:desktop" in profile and "password" not in profile.lower()
    page.locator("#toggle").click()
    page.locator("#disconnect").click()
    page.evaluate("window.dispatchEvent(new Event('online'))")
    assert page.locator("#retry").is_visible()
    page.locator("#retry").click()
    page.locator("#handle").wait_for(state="visible", timeout=60_000)
    assert page.request.post(base + "/api/session", data={}).status == 403
    assert page.request.post(base + "/api/session", headers=headers, data={"destination": "other:3389"}).status == 400
    assert page.request.post(base + "/jet/webapp/session-token", data={}).status == 404
    assert page.request.get(base + "/jet/net/scan").status == 404
    browser.close()
