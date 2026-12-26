// Use the Playwright bundled with the development environment.
const { chromium } = require(require.resolve("playwright", {
  paths: ["/usr/local/lib/node_modules/@playwright/mcp"],
}))
const assert = require("node:assert/strict")
const base = "http://127.0.0.1:4096"

async function run() {
  const browser = await chromium.launch({executablePath: "/usr/bin/chromium"})
  try {
    const page = await browser.newPage({viewport: {width: 360, height: 740}})
    page.setDefaultTimeout(20000)
    const failures = []
    page.on("response", res => {
      if (res.url().startsWith(base) && res.status() === 401) failures.push(res.status())
    })
    await page.goto(base)
    await page.waitForSelector("#profile:enabled")
    assert.equal(await page.inputValue("#profile"), "none")
    await page.selectOption("#profile", "legacy")
    assert.match(await page.inputValue("#rules"), /GPUI/)
    await page.selectOption("#profile", "basic")
    assert.doesNotMatch(await page.inputValue("#rules"), /GPUI|Rust|Adwaita/)
    await page.selectOption("#profile", "custom")
    await page.fill("#rules", "Use the project conventions.")
    assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth))
    await page.fill("#owner", process.env.SETUP_KEY)
    await page.fill("#password", process.env.TEST_PASSWORD)
    await page.fill("#confirm", "incorrect")
    await page.click("button")
    await page.getByText("Пароли не совпадают.").waitFor()
    await page.fill("#confirm", process.env.TEST_PASSWORD)
    await Promise.all([
      page.waitForEvent("framenavigated", frame => frame === page.mainFrame()),
      page.click("button"),
    ])
    // The session page can include a provider API key field (type=password).
    // Check the workspace and our own login controls instead of all secrets.
    await page.getByText("New session", {exact: true}).first().waitFor()
    console.log("OpenCode landing page:", (await page.locator("body").innerText()).slice(0,120))
    assert.equal(await page.locator('#login:visible, #enter:visible, #owner:visible').count(), 0, "Unexpected password prompt")
    assert.equal((await page.request.get(base + "/api/info")).status(), 200, "Setup session is not authenticated")
    assert.equal(await page.locator('#confirm').count(), 0)
    assert.deepEqual(failures, [])
    await page.goto(base + "/_settings")
    await page.waitForSelector("#enable:visible")
    await page.click("#signout")
    await page.waitForSelector("#enter:visible")
    assert.equal((await page.request.get(base + "/api/info")).status(), 401)
    await page.fill("#password", process.env.TEST_PASSWORD)
    await page.click("#enter")
    await page.waitForFunction(() => !document.querySelector("#enter") && document.body?.innerText.trim().length > 8)
    assert.equal((await page.request.get(base + "/api/info")).status(), 200)
    console.log("Login, settings and logout passed")
  } finally {
    await browser.close()
  }
}
run().catch(error => { console.error(error.stack); process.exitCode = 1 })
