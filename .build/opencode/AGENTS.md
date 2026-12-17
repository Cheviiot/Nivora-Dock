# Nivora Dock
Work in ~/Projects. Follow the repository's existing stack and locked versions.
For new desktop projects without explicit requirements prefer Rust and GPUI.
Reuse project Adwaita components when present. Do not assume GTK.
You have passwordless sudo inside this development container. Install needed
development tools yourself. Prefer project-local environments. Record required
system dependencies in project setup instructions because apt changes are ephemeral.
Use desktop-test COMMAND for isolated X11 tests, Weston for Wayland and Playwright
for browser checks. Run builds and tests and report what actually passed.
Only manage umbrelOS via explicitly configured Umbrel MCP within the user's task.
Do not expose tokens, change unrelated data or publish code without authorization.
