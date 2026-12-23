"""End-to-end Chromium test against a local candidate Compose stack."""
import os
from pathlib import Path
from playwright.sync_api import sync_playwright

password = os.environ["RDP_PASSWORD"]
base = os.environ.get("WEB_URL", "http://127.0.0.1:14102")
target = os.environ.get("DESKTOP_TARGET", "desktop:3389")
with sync_playwright() as playwright:
    browser = playwright.chromium.launch(headless=True)
    page = browser.new_page(viewport={"width": 1440, "height": 1000})
    page.goto(base)
    page.get_by_placeholder("Enter username").fill("desktop")
    page.get_by_placeholder("Enter password").fill(password)
    page.get_by_role("button", name="Continue").click()
    page.locator('input[placeholder="Enter hostname"]').fill(target)
    page.get_by_role("button", name="Connect Session").click()
    page.locator('input[name=username]').fill("desktop", timeout=30_000)
    page.locator('input[name=password]').fill(password)
    page.get_by_role("button", name="Login", exact=True).click()
    page.get_by_text("Ctrl + Alt + Del", exact=True).wait_for(timeout=45_000)
    canvas = page.locator("iron-remote-desktop").locator("canvas")
    canvas.wait_for(state="visible")
    page.wait_for_timeout(3000)
    assert canvas.evaluate("(c) => c.width > 640 && c.height > 480")
    page.screenshot(path=os.environ.get("SCREENSHOT", "ubuntu-smoke.png"))
    # The proxy must refuse attempts to mint a token for another address.
    assert page.request.post(
        base + "/jet/webapp/session-token",
        data={"content_type": "ASSOCIATION", "protocol": "rdp",
              "destination": "other:3389", "session_id": "test", "lifetime": 60}
    ).status == 403
    assert page.request.get(base + "/jet/net/scan").status == 404
    browser.close()
