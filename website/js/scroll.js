// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

// Turns the place on the page into numbers from 0 to 1 and gives them to the scenes. Every scene is a pure function of
// these numbers, so scrolling back undoes exactly what scrolling on did.

export const clamp = (v, a = 0, b = 1) => v < a ? a : v > b ? b : v
/** How far t is on the way from a to b. */
export const seg = (t, a, b) => clamp((t - a) / (b - a))
export const mix = (a, b, t) => a + (b - a) * t
/** Starts and ends softly. */
export const ease = t => t < .5 ? 4 * t * t * t : 1 - (2 - 2 * t) ** 3 / 2
/** Arrives softly. */
export const out = t => 1 - (1 - t) ** 3
export const rise = (t, a, b) => ease(seg(t, a, b))
/** In between a and b, out between c and d. */
export const window4 = (t, a, b, c, d) => seg(t, a, b) * (1 - seg(t, c, d))

const calm = matchMedia('(prefers-reduced-motion: reduce)')
export const still = () => calm.matches

const acts = []
let W = 0, H = 0, shown = -1, last = 0, running = false

/**
 * An act is an element with steps in it, or a plain section. `scene.size(W, H, tall)` is called when the window changes,
 * `scene.draw(s, enter)` for each frame while it can be seen: s has the progress of every step, enter that of its arrival.
 */
export function act(el, scene) {
  const steps = [...el.querySelectorAll('.step')]
  acts.push({ el, scene, steps, words: steps.map(split), top: 0, end: 0, marks: [], step: -1, seen: false })
}

/** Cuts a heading into words that can arrive one by one. Screen readers still get the whole. */
function split(step) {
  const copy = step.querySelector('.copy'), h = step.classList.contains('hero') ? null : copy.querySelector('h2')
  if (!h) return { copy, w: [], rest: [] }
  const text = h.textContent.trim()
  h.setAttribute('aria-label', text)
  h.replaceChildren(...text.split(/[ \u00a0]/).flatMap(t => { const s = document.createElement('span'); s.className = 'w'; s.textContent = t; s.ariaHidden = 'true'; return [s, ' '] }))
  return { copy, w: [...h.querySelectorAll('.w')], rest: [...copy.querySelectorAll('p')] }
}

function measure() {
  W = document.documentElement.clientWidth
  H = document.querySelector('.stage').clientHeight
  const tall = W <= 800 || W < H
  const y = scrollY
  for (const a of acts) {
    const r = a.el.getBoundingClientRect()
    a.top = r.top + y; a.end = r.bottom + y
    a.marks = a.steps.map(s => { const b = s.getBoundingClientRect(); return [b.top + y, b.height - H] })
    if (!a.steps.length) a.marks = [[a.top, Math.max(1, a.end - a.top - H)]]
    a.scene.size?.(W, H, tall)
    a.step = -1
  }
  shown = -1
  wake()
}

/** The heading comes word by word, stays, and goes. */
function caption(c, t, final) {
  const on = t > 0 && (t < 1 || final)
  c.copy.style.visibility = on ? 'visible' : 'hidden'
  if (!on || !c.w.length) return
  const go = final ? 0 : seg(t, .86, .98)
  c.w.forEach((w, i) => {
    const k = out(seg(t, .02 + i * .025, .13 + i * .025))
    w.style.opacity = k * (1 - go)
    w.style.transform = `translateY(${(1 - k) * .5 - go * .3}em)`
  })
  c.rest.forEach((p, i) => {
    const k = seg(t, .12 + i * .06, .24 + i * .06)
    p.style.opacity = k * (1 - go)
    p.style.transform = `translateY(${(1 - out(k)) * 18}px)`
  })
}

/** The opening text stands from the start and leaves before the devices come apart. */
function opening(copy, hint, t) {
  hint.style.opacity = 1 - seg(t, 0, .05)
  hint.style.visibility = t < .05 ? 'visible' : 'hidden'
  const k = seg(t, .06, .34)
  copy.style.opacity = 1 - k
  copy.style.transform = `translateY(${(-k * k * 12).toFixed(2)}vh)`
  copy.style.visibility = k < 1 ? 'visible' : 'hidden'
}

const nav = document.querySelector('.nav')
function paint(y) {
  let dark = false
  for (const a of acts) {
    const seen = y + H > a.top - 80 && y < a.end + 80
    if (y + 32 >= a.top && y + 32 < a.end) dark = !!a.dark
    if (!seen) { a.seen = false; continue }
    const s = a.marks.map(([top, way]) => clamp((y - top) / way))
    if (still() && a.steps.length) rest(a, s, y)
    else {
      a.words.forEach((c, i) => a.steps[i].classList.contains('hero') ? opening(c.copy, a.steps[i].querySelector('.down'), s[i]) : caption(c, s[i], i === s.length - 1))
      a.scene.draw(s, clamp((y + H - a.top) / H), y - a.top)
    }
    a.seen = true
    a.dark = a.scene.dark?.(s) ?? false
    if (y + 32 >= a.top && y + 32 < a.end) dark = a.dark
  }
  const theme = dark ? 'dark' : 'light'
  if (nav.dataset.theme !== theme) nav.dataset.theme = theme
}

/** For those who want no movement: each step shows its finished picture, and the next one fades in. */
function rest(a, s) {
  let n = s.findIndex(t => t < 1)
  if (n < 0) n = s.length - 1
  if (n === a.step) return
  a.step = n
  a.words.forEach((c, i) => { c.copy.style.visibility = i === n ? 'visible' : 'hidden' })
  a.scene.draw(s.map((_, i) => i < n ? 1 : i > n ? 0 : +(a.steps[i].dataset.rest ?? 0)), 1, 0)
  a.steps[n].parentElement.querySelector('.stage').animate([{ opacity: 0 }, { opacity: 1 }], 250)
}

/** Follows the scroll position with a little inertia, and sleeps as soon as it has arrived. */
function frame(now) {
  const dt = Math.min(50, now - last) || 16
  last = now
  const goal = scrollY
  shown = shown < 0 || still() || Math.abs(goal - shown) > H * 3 ? goal : shown + (goal - shown) * (1 - Math.exp(-dt / 70))
  if (Math.abs(goal - shown) < .4) shown = goal
  paint(shown)
  running = shown !== goal
  if (running) requestAnimationFrame(frame)
}
function wake() { if (!running) { running = true; last = performance.now(); requestAnimationFrame(frame) } }

export function start() {
  addEventListener('scroll', wake, { passive: true })
  let w = 0, h = 0
  // A phone's address bar changes the height all the time; only real changes count.
  new ResizeObserver(() => { const e = document.documentElement; if (e.clientWidth !== w || Math.abs(document.body.scrollHeight - h) > 4) { w = e.clientWidth; h = document.body.scrollHeight; measure() } }).observe(document.body)
  addEventListener('resize', measure)
  calm.addEventListener('change', measure)
  document.fonts?.ready.then(measure)
  measure()
}
