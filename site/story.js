const get = (id) => document.getElementById(id)
const still = matchMedia('(prefers-reduced-motion: reduce)').matches
const parts = [...document.querySelectorAll('[data-part]')]
let paused = still
let inView = true
let wake = () => {}

// Waits, and stays there while the story is paused or out of sight.
async function wait(ms) {
  await new Promise((done) => setTimeout(done, ms))
  while (paused || !inView || document.hidden) await new Promise((done) => { wake = done })
}

async function press(id, keys) {
  const box = get(id)
  box.replaceChildren(...keys.map((key) => Object.assign(document.createElement('kbd'), { textContent: key })))
  box.classList.add('on')
  await wait(420)
  box.classList.add('down')
  await wait(200)
  box.classList.remove('down')
  setTimeout(() => box.classList.remove('on'), 420)
}

async function tap(id) {
  get(id).classList.add('tap')
  await wait(380)
  setTimeout(() => get(id).classList.remove('tap'), 400)
}

function middle(id) {
  const box = get(id).getBoundingClientRect(), scene = get('scene').getBoundingClientRect()
  return [box.left + box.width / 2 - scene.left, box.top + box.height / 2 - scene.top]
}

// The text flies from one device to another as a slip of paper.
async function fly(from, to, text) {
  const [x1, y1] = middle(from), [x2, y2] = middle(to)
  const top = Math.min(y1, y2) - Math.min(190, 60 + Math.abs(x2 - x1) * .25)
  const path = `M${x1} ${y1}Q${(x1 + x2) / 2} ${top} ${x2} ${y2}`
  get('trail').setAttribute('d', path)
  get('shown').setAttribute('d', path)
  const slip = get('slip'), lean = x2 > x1 ? 1 : -1, time = { duration: 1250, easing: 'cubic-bezier(.5, 0, .2, 1)' }
  slip.lastElementChild.textContent = text
  slip.style.offsetPath = `path("${path}")`
  get('trail').animate({ opacity: [.95, .95, 0], offset: [0, .75, 1] }, { duration: 1900 })
  get('shown').animate({ strokeDashoffset: [1, 0] }, { ...time, fill: 'forwards' })
  slip.animate([
    { offsetDistance: '0%', opacity: 0, transform: 'scale(.6)' },
    { opacity: 1, transform: `scale(1.08) rotate(${-5 * lean}deg)`, offset: .18 },
    { opacity: 1, transform: `scale(1.08) rotate(${4 * lean}deg)`, offset: .78 },
    { offsetDistance: '100%', opacity: 0, transform: 'scale(.7)' },
  ], time)
  await wait(1180)
}

const show = (id) => get(id).classList.remove('empty')
async function paste(id, keys, where) {
  const field = get(id).closest('.field')
  field?.classList.add('here')
  await press(where, keys)
  show(id)
  await wait(300)
  field?.classList.remove('here')
}

async function story() {
  const address = '48 Canal Road, flat 12', code = 'Gate code 4471'
  for (;;) {
    for (const part of parts) part.classList.add('empty')
    await wait(900)
    get('mac-address').classList.add('on')
    await wait(750)
    await press('mac-keys', ['⌘', 'C'])
    await fly('mac-address', 'pc-address', address)
    await paste('pc-address', ['Ctrl', 'V'], 'pc-keys')
    await wait(500)
    await tap('receive')
    await fly('mac-address', 'phone-address', address)
    show('phone-address')
    get('mac-address').classList.remove('on')
    await wait(1100)
    show('phone-code')
    await wait(700)
    get('phone-pick').classList.add('on')
    await wait(650)
    await tap('send')
    await fly('phone-code', 'mac-code', code)
    await paste('mac-code', ['⌘', 'V'], 'mac-keys')
    await fly('mac-code', 'pc-code', code)
    await paste('pc-code', ['Ctrl', 'V'], 'pc-keys')
    get('phone-pick').classList.remove('on')
    await wait(3200)
  }
}

function label() { get('pause').textContent = paused ? 'Play the animation' : 'Pause the animation' }
let started = false
function play() { if (!started) { started = true; story() } wake() }
get('pause').onclick = () => { paused = !paused; label(); if (!paused) play() }
document.onvisibilitychange = () => wake()
new IntersectionObserver(([scene]) => { inView = scene.isIntersecting; wake() }).observe(get('scene'))
label()
if (!paused) play() // Otherwise the finished story stays on screen.

// The newer copy lands on the older one the first time it is seen.
if (!still) {
  const counts = document.querySelector('.counts')
  counts.classList.add('waiting')
  new IntersectionObserver(([seen]) => { if (seen.isIntersecting) counts.classList.remove('waiting') }, { threshold: .8 }).observe(counts)
}
