"""Real Chromium check of localized login and the original hosted marketplace."""
import os
from playwright.sync_api import sync_playwright, expect

base = os.getenv("MCPHUB_URL", "http://127.0.0.1:14098").rstrip("/")
with sync_playwright() as playwright:
    browser = playwright.chromium.launch()
    context = browser.new_context(locale="ru-RU")
    page = context.new_page()
    page.goto(base + "/login")
    expect(page.locator("html")).to_have_attribute("lang", "ru", timeout=20000)
    expect(page.get_by_label("Имя пользователя", exact=True)).to_be_visible()
    page.locator("#username").fill("admin")
    page.locator("#password").fill(os.environ["APP_PASSWORD"])
    page.locator('button[type="submit"]').click()
    page.wait_for_url(lambda url: "/login" not in url, timeout=20000)
    with page.expect_response(lambda response:
            "/api/market/catalog/modelcontextprotocol/servers--time" in response.url,
            timeout=30000) as registry:
        page.goto(base + "/market?entry=modelcontextprotocol%2Fservers--time")
    assert registry.value.ok, "Registry detail request failed"
    expect(page.get_by_role("heading", name="time", exact=True)).to_be_visible(timeout=20000)
    expect(page.get_by_role("button", name="Установить · uvx")).to_be_visible(timeout=20000)
    expect(page.locator("html")).to_have_attribute("lang", "ru")
    page.get_by_role("button", name="Установить · uvx").click()
    dialog = page.get_by_role("dialog")
    dialog.locator("#server-name").fill("time-ui")
    dialog.locator('input[value="--local-timezone=${TZ}"]').fill("--local-timezone=UTC")
    with page.expect_response(lambda response:
            response.request.method == "POST" and response.url.endswith("/api/servers"),
            timeout=120000) as installed:
        dialog.locator('button[type="submit"]').click()
    assert installed.value.ok and installed.value.json()["success"], "Registry installation failed"
    expect(dialog).not_to_be_visible(timeout=20000)
    browser.close()
print("Russian browser login and Registry installation passed")
