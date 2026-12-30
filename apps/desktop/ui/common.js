const { invoke } = window.__TAURI__.core
const get = (id) => document.getElementById(id)
const shown = {}

// Redraws a list only when it changed, so buttons keep their focus.
// Names and clips come from other devices, so they are only ever set as text.
function list(id, items, row) {
  const key = JSON.stringify(items)
  if (shown[id] === key) return
  shown[id] = key
  get(id).replaceChildren(...items.map((item) => {
    const li = document.createElement('li')
    li.append(...row(item))
    return li
  }))
}

function make(tag, text, onclick) {
  const element = document.createElement(tag)
  element.textContent = text
  if (onclick) element.onclick = onclick
  return element
}

// A button that acts on the second click, for things that cannot be undone.
function confirmButton(button, action) {
  const text = button.textContent
  button.onclick = async () => {
    if (button.textContent === text) { button.textContent = `Really ${text.toLowerCase()}?`; return }
    button.textContent = text
    await action()
  }
  button.onblur = () => { button.textContent = text }
  return button
}
