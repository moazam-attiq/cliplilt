const { invoke } = window.__TAURI__.core
const get = (id) => document.getElementById(id)

// Names and clips come from other devices, so they are only ever set as text.
function make(tag, text, name) {
  const element = document.createElement(tag)
  element.textContent = text
  if (name) element.className = name
  return element
}

function icon(name) {
  const box = document.createElement('template')
  box.innerHTML = `<svg class="i" aria-hidden="true"><use href="#${name}"/></svg>`
  return box.content.firstChild
}

// Redraws a list only when it changed. A control with a `data-key` keeps its focus.
const shown = {}
function draw(id, state, rows) {
  const key = JSON.stringify(state)
  if (shown[id] === key) return
  shown[id] = key
  const focused = get(id).contains(document.activeElement) && document.activeElement.dataset.key
  get(id).replaceChildren(...rows())
  if (focused) [...get(id).querySelectorAll('[data-key]')].find((e) => e.dataset.key === focused)?.focus()
}

let hiding
function say(text) {
  get('toast').textContent = text
  get('toast').classList.add('on')
  clearTimeout(hiding)
  hiding = setTimeout(() => get('toast').classList.remove('on'), 4000)
}

// Runs a command and shows its error instead of failing silently.
async function run(done, command, values) {
  try {
    await invoke(command, values)
    if (done) say(done)
  } catch (error) { say(error) }
  await refresh()
}

// Acts on the second click, for things that cannot be undone.
function confirmed(button, action) {
  const text = button.textContent
  button.onclick = () => {
    if (button.textContent === text) { button.textContent = `Really ${text.toLowerCase()}?`; return }
    button.textContent = text
    action()
  }
  // Clicking does not focus a button on the Mac, so leaving it with the mouse counts too.
  button.onblur = button.onmouseleave = () => { button.textContent = text }
  return button
}

// Devices

let devices = []
let open = null

function state(d) {
  if (!d.on) return 'Turned off here'
  if (d.kind === 'phone') return 'Sends on a tap'
  if (!d.connected) return 'Looking for it'
  return d.off_there ? 'Turned off there' : 'Connected'
}

function deviceRow(d) {
  const row = make('li', '', `device${d.on ? '' : ' off'}${open === d.id ? ' open' : ''}`)
  const line = make('div', '', 'line')
  const who = make('button', '', 'who')
  const words = make('span', '')
  words.style.minWidth = 0
  words.append(make('span', d.name, 'name'), make('span', state(d), `state${state(d) === 'Connected' ? ' good' : ''}`))
  who.append(icon(d.kind === 'phone' ? 'iphone' : 'laptop'), words)
  who.setAttribute('aria-expanded', open === d.id)
  who.dataset.key = `who ${d.id}`
  who.onclick = () => { open = open === d.id ? null : d.id; drawDevices() }

  // A real checkbox, so the keyboard and screen readers work.
  const box = make('input', '')
  box.type = 'checkbox'
  box.setAttribute('role', 'switch')
  box.setAttribute('aria-label', `Sync with ${d.name}`)
  box.dataset.key = `switch ${d.id}`
  box.checked = d.on
  box.onchange = () => {
    delete shown.devices // Draws the real state again, even if the change failed.
    run('', 'set_enabled', { id: d.id, enabled: box.checked })
  }
  line.append(who, box)
  row.append(line)

  if (open === d.id) {
    const more = make('div', '', 'more')
    if (state(d) === 'Looking for it') more.append(make('p', 'Both need the same network with ClipLilt open. On Windows, check that the firewall allows it. Some guest networks keep devices apart'))
    if (state(d) === 'Turned off there') more.append(make('p', `Turn this computer on in ClipLilt on ${d.name}`))
    more.append(make('p', `Linked ${local(d.at).toLocaleDateString([], { dateStyle: 'medium' })}`))
    const remove = confirmed(make('button', 'Remove', 'danger'), () => run(`Removed ${d.name}`, 'remove', { id: d.id }))
    remove.dataset.key = `remove ${d.id}`
    more.append(remove)
    row.append(more)
  }
  return row
}

function drawDevices() {
  get('no-devices').hidden = devices.length > 0
  draw('devices', [devices, open], () => devices.map(deviceRow))
}

// History

const local = (at) => new Date(`${at.replace(' ', 'T')}Z`)
const clock = (at) => local(at).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })

function day(at) {
  const date = new Date()
  if (local(at).toDateString() === date.toDateString()) return 'Today'
  date.setDate(date.getDate() - 1)
  if (local(at).toDateString() === date.toDateString()) return 'Yesterday'
  return local(at).toLocaleDateString([], { weekday: 'long', day: 'numeric', month: 'long' })
}

const copy = (clip) => run('Copied', 'copy_clip', { id: clip.id })

function historyRows(clips) {
  const rows = []
  let last
  for (const clip of clips) {
    if (day(clip.at) !== last) rows.push(make('h3', last = day(clip.at), 'day'))
    const row = make('button', '')
    const text = make('span', clip.preview)
    text.dir = 'auto'
    row.append(text, make('span', clip.source, 'from'), make('span', clock(clip.at), 'when'), make('span', 'Copy', 'act'))
    row.dataset.key = clip.id
    row.onclick = () => copy(clip)
    rows.push(row)
  }
  return rows
}

function drawHistory(clips, latest, words) {
  get('latest').textContent = latest ? latest.preview : 'Nothing copied yet'
  get('from').textContent = latest ? `From ${latest.source}, ${day(latest.at).toLowerCase()} at ${clock(latest.at)}` : 'Copy some text and it appears here'
  get('again').hidden = !latest
  get('again').onclick = () => copy(latest)
  get('clear').hidden = !latest
  const rest = words ? clips : clips.slice(1) // The newest is on the sheet above.
  draw('history', [rest, words, new Date().toDateString()], () => rest.length || !words
    ? historyRows(rest)
    : [make('p', `Nothing in history matches “${words}”`, 'empty')])
}

async function refresh() {
  const words = get('words').value
  const now = await invoke('history', { words })
  const latest = words ? (await invoke('history', { words: '' })).clips[0] : now.clips[0]
  if (words !== get('words').value) return // A newer search is on its way.
  get('paused').hidden = !now.paused
  get('pause').checked = now.paused
  devices = now.devices
  drawDevices()
  drawHistory(now.clips, latest, words)
}

// Linking. The end of the address says which screen is open, so the menu can choose it.

let codes = null // The iPhone's QR codes, while they work.
let chosen = null // A computer found on this network.
let typing = false // Its IP address is typed instead.
let queue = Promise.resolve()
let turn = 0

const screen = () => location.hash.slice(1)
const go = (name) => { location.hash = name }

function step(number) {
  get('step1').hidden = number !== 1
  get('step2').hidden = number !== 2
  for (const n of [1, 2]) {
    const item = get(`s${n}`)
    if (n === number) item.setAttribute('aria-current', 'step')
    else item.removeAttribute('aria-current')
    item.firstChild.replaceChildren(n < number ? icon('check') : String(n))
  }
  if (!codes) return
  get('scan').hidden = false
  // Both drawings are made by the app itself.
  get('qr').innerHTML = number === 1 ? codes.certificate : codes.connect
  get('qr').firstChild.setAttribute('role', 'img')
  get('qr').firstChild.setAttribute('aria-label', `QR code for step ${number}`)
}

function showCode(code, note) {
  get('sheet').classList.toggle('ended', !code)
  get('code').textContent = code ? `${code.slice(0, 4)} ${code.slice(4)}` : note
  get('code-note').hidden = !code
}

// Instead of the QR codes: why there are none, and a way to get new ones.
function endCodes(why) {
  codes = null
  const again = make('button', 'Show new codes', 'onpaper')
  again.onclick = start
  const box = make('div', '', 'ended-codes')
  box.append(make('p', why), again)
  get('scan').hidden = true
  get('qr').replaceChildren(box)
}

// Opens what this screen needs. The app closes whatever the screen before it had open.
// One at a time, and only for the newest screen, so a quick change cannot leave the wrong one open.
function start() {
  const mine = ++turn
  queue = queue.then(async () => {
    if (mine !== turn) return
    if (screen() === 'computer') {
      try { showCode(await invoke('new_code')) } catch (error) { showCode('', error) }
    } else if (screen() === 'phone') {
      try {
        const made = await invoke('new_phone')
        if (mine !== turn) return
        codes = made
        get('fingerprint').textContent = codes.fingerprint.match(/(.. ?){1,8}/g).join('\n')
        step(1)
      } catch (error) { endCodes(error) }
    } else await invoke('close_setup')
  })
}

function route() {
  const linking = screen() !== ''
  get('home').hidden = linking
  get('linking').hidden = !linking
  get('link').setAttribute('aria-current', linking)
  get('for-computer').hidden = screen() !== 'computer'
  get('for-phone').hidden = screen() !== 'phone'
  get('as-computer').setAttribute('aria-pressed', screen() === 'computer')
  get('as-phone').setAttribute('aria-pressed', screen() === 'phone')
  codes = null
  get('qr').replaceChildren()
  get('code').textContent = ''
  get('result').textContent = ''
  step(1)
  start()
  if (linking) { get('link-title').focus(); refreshLinking() }
}

async function refreshLinking() {
  if (!screen()) return
  const now = await invoke('overview')
  get('name').textContent = now.name
  if (now.message && screen() === 'computer') showCode('', now.message)
  if (now.message && screen() === 'phone' && codes) endCodes(now.message)

  if (!now.found.some((f) => f.address === chosen?.address)) chosen = now.found.length === 1 ? now.found[0] : null
  const manual = typing || !now.searching
  get('manual').hidden = !now.searching
  get('manual').textContent = typing ? 'Choose from the list' : 'Use an IP address'
  get('by-address').hidden = !manual
  get('code-label').textContent = `Code shown on ${!manual && chosen ? chosen.name : 'the other computer'}`
  get('searching').textContent = !now.searching ? "This network can't be searched"
    : manual ? 'You find it in the network settings of that computer'
      : now.found.length ? 'Found on this network' : 'Looking for computers with ClipLilt open'
  const found = manual ? [] : now.found
  draw('found', [found, chosen], () => found.map((f) => {
    const row = make('button', '')
    row.append(icon('laptop'), make('span', f.name), icon('check'))
    row.setAttribute('aria-pressed', f.address === chosen?.address)
    row.dataset.key = f.address
    row.onclick = () => { chosen = f; get('other-code').focus(); refreshLinking() }
    return row
  }))
}

function result(text, bad) {
  get('result').textContent = text
  get('result').classList.toggle('bad', !!bad)
}

get('form').onsubmit = async (event) => {
  event.preventDefault()
  const address = get('by-address').hidden ? chosen?.address ?? '' : get('address').value
  get('submit').disabled = true
  result('Linking')
  try {
    const name = await invoke('pair_with', { address, code: get('other-code').value })
    get('form').reset()
    result(`Linked with ${name}`)
    refresh()
  } catch (error) { result(error, true) }
  get('submit').disabled = false
}

get('manual').onclick = async () => {
  typing = !typing
  await refreshLinking()
  if (typing) get('address').focus()
}
get('words').oninput = refresh
get('pause').onchange = () => run('', 'set_paused', { paused: get('pause').checked })
get('resume').onclick = () => run('', 'set_paused', { paused: false })
confirmed(get('clear'), () => run('History cleared', 'clear_history'))
get('link').onclick = get('as-computer').onclick = () => go('computer')
get('as-phone').onclick = () => go('phone')
get('close').onclick = get('finish').onclick = () => go('')
get('new-code').onclick = start
get('next').onclick = () => step(2)
get('back').onclick = () => step(1)
window.onhashchange = route
get('firewall').hidden = !navigator.userAgent.includes('Windows')

route()
refresh()
setInterval(() => { refresh(); refreshLinking() }, 1000)
