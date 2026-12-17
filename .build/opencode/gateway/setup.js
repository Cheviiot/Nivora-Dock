const form = document.querySelector("form")
const button = form.querySelector("button")
const message = document.querySelector("#message")
button.disabled = false
form.onsubmit = async event => {
  event.preventDefault()
  const password = document.querySelector("#password").value
  const confirm = document.querySelector("#confirm").value
  if (password !== confirm) {
    message.textContent = "Пароли не совпадают."
    return
  }
  message.textContent = ""
  button.disabled = true
  button.textContent = "Запускаем OpenCode…"
  try {
    const response = await fetch("/_setup", {
      method: "POST",
      headers: {"Content-Type": "application/json"},
      body: JSON.stringify({password, confirm}),
    })
    if (response.status === 204 || response.status === 409) {
      form.reset()
      location.replace("/")
      return
    }
    message.textContent = response.status === 400
      ? "Введите от 12 символов до 256 байт. Пароль не может состоять только из пробелов."
      : "Не удалось сохранить пароль. Обновите страницу и повторите попытку."
  } catch {
    message.textContent = "Нет связи с сервером. Обновите страницу."
  }
  button.disabled = false
  button.textContent = "Открыть OpenCode"
}
