"""End-to-end test of automatic desktop access and restricted session broker."""
import os
from playwright.sync_api import sync_playwright

base = os.environ.get("WEB_URL", "http://127.0.0.1:14102")
headers = {"Origin": base, "X-Desktop-Request": "1"}
with sync_playwright() as playwright:
    browser = playwright.chromium.launch(headless=True)
    page = browser.new_page(viewport={"width": 1440, "height": 1000})
    page.goto(base)
    page.locator("#handle").wait_for(state="visible", timeout=90_000)
    assert page.locator("input").count() == 0
    canvas = page.locator("iron-remote-desktop").locator("canvas")
    canvas.wait_for(state="visible")
    assert canvas.evaluate("(c) => c.width > 640 && c.height > 480")
    page.wait_for_timeout(1500)
    page.screenshot(path=os.environ.get("SCREENSHOT", "ubuntu-smoke.png"))
    page.locator("#toggle").click()
    page.locator("#disconnect").click()
    page.locator("#retry").click()
    page.locator("#handle").wait_for(state="visible", timeout=60_000)
    assert page.request.post(base + "/api/session", data={}).status == 403
    assert page.request.post(base + "/api/session", headers=headers, data={"destination": "other:3389"}).status == 400
    assert page.request.post(base + "/jet/webapp/session-token", data={}).status == 404
    assert page.request.get(base + "/jet/net/scan").status == 404
    browser.close()
