const form = document.querySelector("form")
const button = form.querySelector("button")
const message = document.querySelector("#message")
const profile = document.querySelector("#profile")
const rules = document.querySelector("#rules")
const hint = document.querySelector("#hint")
const credentials = document.querySelector("#credentials")
const password = document.querySelector("#password")
const confirmPassword = document.querySelector("#confirm")
let draft = ""

async function init() {
  const response = await fetch("/_setup/options", {cache: "no-store"})
  if (response.status === 404) return location.replace("/")
  if (!response.ok) throw new Error()
  const options = await response.json()
  credentials.hidden = options.configured
  document.querySelector("#owner").disabled = options.configured
  password.disabled = confirmPassword.disabled = options.configured
  if (options.configured) document.querySelector("h1").textContent = "Правила для всех проектов"
  if (options.current === "keep") {
    profile.replaceChildren(new Option("Сохранить мой AGENTS.md", "keep"))
    hint.textContent = "Мы нашли ваш файл правил. Он останется без изменений."
  } else {
    profile.value = options.current
    profile.disabled = false
    const hints = {
      none: "OpenCode будет использовать инструкции из самих проектов.",
      basic: "Учитывать соглашения проекта и проверять результат. Без предпочтений по технологиям.",
      legacy: "Прежний шаблон. Для новых настольных приложений предпочтительны Rust и GPUI. В проектах с Adwaita используются готовые компоненты.",
      custom: "Введите инструкции в Markdown. До 32 КБ. Не добавляйте пароли и токены.",
    }
    function show() {
      const mode = profile.value
      hint.textContent = hints[mode]
      document.querySelector("#preview").hidden = mode === "none"
      rules.value = mode === "custom" ? draft : options[mode] || ""
      rules.required = mode === "custom"
      rules.readOnly = mode !== "custom"
    }
    rules.oninput = () => { draft = rules.value }
    profile.onchange = show
    show()
  }
  button.disabled = false
}

form.onsubmit = async event => {
  event.preventDefault()
  if (button.disabled) return
  if (password.value !== confirmPassword.value) {
    message.textContent = "Пароли не совпадают."
    return
  }
  const custom = profile.value === "custom" ? rules.value : ""
  if (profile.value === "custom" && (!custom.trim() || new Blob([custom]).size > 32768)) {
    message.textContent = "Введите текст правил объёмом до 32 КБ."
    return
  }
  message.textContent = ""
  button.disabled = true
  button.textContent = "Запускаем OpenCode…"
  try {
    const response = await fetch("/_setup", {
      method: "POST",
      headers: {"Content-Type": "application/json"},
      body: JSON.stringify({
        owner: document.querySelector("#owner").value.trim(),
        password: password.value, confirm: confirmPassword.value,
        profile: profile.value, rules: custom,
      }),
    })
    if (response.status === 204 || response.status === 409) {
      const settings = document.querySelector("#remote").checked
      form.reset()
      location.replace(settings ? "/_settings" : "/")
      return
    }
    const errors = {
      400: "Пароль должен содержать от 12 символов до 256 байт.",
      401: "Проверьте код установки. После 10 ошибок подождите минуту.",
      412: "Файл правил изменился. Обновите страницу.",
      422: "Проверьте текст правил. Допустимо до 32 КБ.",
    }
    message.textContent = errors[response.status] || "Не удалось сохранить настройки. Обновите страницу."
  } catch {
    message.textContent = "Нет связи с сервером. Обновите страницу."
  }
  button.disabled = false
  button.textContent = "Открыть OpenCode"
}
init().catch(() => { hint.textContent = "Не удалось загрузить настройки. Обновите страницу." })
