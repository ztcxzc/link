// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

// The PC and the tablet: from the opening to the keyboard.
import { seg, mix, rise, out, window4 } from '../scroll.js'

const CODE = '482917', TYPED = 'Do not forget the map'
const ROWS = ['qwertyuiop', 'asdfghjkl', 'zxcvbnm', ' ']
const EXTRA = ['Esc', 'Tab', 'Ctrl', 'Alt', 'Win', 'Del', '\u2190', '\u2191', '\u2193', '\u2192', 'F1\u2013F12']
const style = (e, o) => Object.assign(e.style, o)
const move = (x, y, s = 1) => `translate3d(${x.toFixed(2)}px,${y.toFixed(2)}px,0) scale(${s.toFixed(4)})`

export default function (el) {
  const $ = q => el.querySelector(q), all = q => [...el.querySelectorAll(q)]
  const stage = $('.stage'), pc = $('.pc'), pad = $('.pad'), night = $('.night'), pings = all('.ping')
  // The same desktop, twice.
  const desks = [pc, pad].map(d => {
    const desk = document.getElementById('desk').content.firstElementChild.cloneNode(true)
    d.querySelector('.screen').prepend(desk)
    const q = s => desk.querySelector(s)
    return { zoom: q('.zoom'), notes: q('.notes'), doc: q('.doc'), text: q('.typed span'), ptr: q('.ptr') }
  })
  const setup = $('.setup'), found = $('.found'), code = $('.code'), boxes = all('.code li'), pads = all('.keys u')
  const chip = $('.chip'), fingers = all('.finger'), board = $('.board')
  board.append(...[EXTRA, ...ROWS].map(r => { const d = document.createElement('div'); d.append(...[...r].map(k => { const u = document.createElement('u'); u.textContent = k; if (k === ' ') u.className = 'space'; return u })); return d }))
  const keys = Object.fromEntries([...board.querySelectorAll('u')].map(u => [u.textContent, u]))
  const [faint, edge, full] = all('.wire path'), dots = all('.wire circle')
  const words = el.querySelector('.hero .buttons')
  let W, H, tall, P, hit, hitKey, written = -1

  // Where the devices are: centre as a part of the window, and the width of the drawing's 1000 pixels.
  function size(w, h, t) {
    [W, H, tall] = [w, h, t]
    const u = Math.min(W / 1440, H / 860)
    // The opening picture takes the room that the text leaves: beside it, or below it.
    el.style.setProperty('--free', tall ? '100vw' : `${.725 * W - 385 * u}px`)
    const below = tall ? words.getBoundingClientRect().bottom - words.closest('.copy').getBoundingClientRect().top + 14 : 0
    const s = Math.min((H - below - 22) / 1028, .94 * W / 1200, .7), y = below + (H - below - 1028 * s) * .45 + 460 * s
    P = tall ? {
      start: { pc: [.5, y / H, s], pad: [.5 + 255 * s / W, (y + 347 * s) / H, s * .758] },
      apart: { pc: [.5, .27, Math.min(.72 * W, .38 * H) / 1200], pad: [.5, .59, Math.min(.7 * W, .4 * H) / 900] },
      near: { pc: [.5, .225, Math.min(.68 * W, .36 * H) / 1200], pad: [.5, .543, Math.min(.92 * W, .5 * H) / 900] },
    } : {
      start: { pc: [.725, .47, .62 * u], pad: [.835, .72, .47 * u] },
      apart: { pc: [.27, .39, .5 * u], pad: [.75, .4, .6 * u] },
      near: { pc: [.665, .5 - .172 * u * 860 / H, .43 * u], pad: [.725, .5 + .207 * u * 860 / H, .58 * u] },
    }
  }

  function wire(a, b, drawn, solid, dim, white) {
    const d = `M${a[0].toFixed(1)} ${a[1].toFixed(1)}L${b[0].toFixed(1)} ${b[1].toFixed(1)}`
    faint.setAttribute('d', d); full.setAttribute('d', d); edge.setAttribute('d', d)
    const long = Math.hypot(b[0] - a[0], b[1] - a[1])
    faint.style.opacity = dim
    style(full, { strokeDasharray: `${(long * drawn).toFixed(1)} ${long + 20}`, opacity: drawn > .002 ? solid : 0 })
    style(edge, { strokeDasharray: full.style.strokeDasharray, opacity: full.style.opacity * white })
    dots[0].setAttribute('transform', `translate(${a})`); dots[1].setAttribute('transform', `translate(${b})`)
    dots.forEach(c => { c.style.opacity = solid })
  }

  function draw([hero, find, pair, touch, steer, two, type]) {
    // Their places.
    const go = rise(hero, .25, 1), near = rise(touch, 0, .3)
    const place = k => [0, 1, 2].map(i => mix(mix(P.start[k][i], P.apart[k][i], go), P.near[k][i], near))
    const [a, b] = [place('pc'), place('pad')]
    const A = [a[0] * W, a[1] * H], B = [b[0] * W, b[1] * H]
    pc.style.transform = move(A[0] - 600 * a[2], A[1] - 460 * a[2], a[2])
    pad.style.transform = move(B[0] - 450 * b[2], B[1] - 291 * b[2], b[2])
    night.style.opacity = rise(hero, .3, .85)
    el.classList.toggle('deep', hero > .55)

    // The line between them: joined as in the logo, let go, looked for, joined again.
    const side = (c, w, h, s, dir) => tall ? [c[0], c[1] + dir * h / 2 * s] : [c[0] + dir * w / 2 * s, c[1]]
    const blend = (p, q) => [mix(p[0], q[0], go), mix(p[1], q[1], go)]
    const from = blend([A[0] - 60 * a[2], A[1] - 130 * a[2]], tall ? side(A, 1200, 940, a[2], 1) : side([A[0], A[1] - 60 * a[2]], 1200, 0, a[2], 1))
    const to = blend([B[0] + 20 * b[2], B[1]], side(B, 900, 582, b[2], -1))
    const joined = rise(pair, .66, .8)
    wire(from, to, hero < .3 ? 1 - rise(hero, .05, .3) : joined, 1 - rise(touch, 0, .15), rise(find, .45, .6) * (1 - joined), 1 - go)
    pings.forEach((p, i) => {
      const t = seg(find, .06 + i * .2, .5 + i * .2), r = Math.hypot(to[0] - from[0], to[1] - from[1]) * 1.15
      style(p, { transform: move(from[0], from[1], t * r / 500), opacity: t > 0 && t < 1 ? (1 - t) * .9 : 0 })
    })

    // What is on the screens.
    const app = window4(hero, .55, .75, 2, 3), asks = rise(pair, .04, .14), done = rise(pair, .74, .86)
    style(found, { opacity: app * (1 - done), visibility: app && done < 1 ? 'visible' : 'hidden' })
    found.firstElementChild.style.opacity = rise(find, .4, .56)
    style(code, { opacity: asks * (1 - done), visibility: asks && done < 1 ? 'visible' : 'hidden' })
    style(setup, { opacity: asks * (1 - done), visibility: asks && done < 1 ? 'visible' : 'hidden' })
    const n = Math.floor(seg(pair, .22, .64) * 6.999)
    boxes.forEach((x, i) => { x.textContent = i < n ? CODE[i] : ''; x.style.setProperty('--box', i === n ? '#5EB1FF' : '#1A1C20') })
    const now = seg(pair, .22, .64) * 7 % 1 < .5 && n > 0 && pair < .66 ? pads[(+CODE[n - 1] + 9) % 10] : null
    if (now !== hit) { hit?.classList.remove('hit'); now?.classList.add('hit'); hit = now }

    // Fingers, the pointer, and what they do. Places are those on the desktop of 1600 x 1000.
    const f = [[0, 0, 0, 1], [0, 0, 0, 1]] // x, y, how visible, size
    let ptr = [420, 520]
    if (touch > 0) {
      const t = out(seg(touch, .3, .5)), down = window4(touch, .5, .54, .56, .62)
      f[0] = [mix(1330, 892, t), mix(620, 947, t), window4(touch, .28, .36, .66, .74), 1 - down * .28]
      if (touch > .52) ptr = [886, 940]
    }
    const opened = rise(touch, .55, .7)
    const drag = rise(steer, .56, .84)
    if (steer > 0) {
      const t = rise(steer, .14, .42)
      ptr = [mix(886, 880, t) + drag * 260, mix(940, 214, t) - drag * 60]
      const tap = Math.max(window4(steer, .44, .455, .46, .475), seg(steer, .49, .505) * (1 - seg(steer, .86, .9)))
      f[0] = [mix(1300, 1296, t) + drag * 170, mix(850, 420, t) - drag * 40, window4(steer, .06, .13, .88, .95), 1 - tap * .28]
    }
    const scroll = rise(two, .1, .4) * 330, closer = rise(two, .5, .72) * (1 - rise(two, .86, 1))
    if (two > 0) {
      ptr = [1140, 154]
      const first = window4(two, .03, .1, .4, .45), second = window4(two, .46, .5, .74, .8), s = two < .455
      const w = mix(70, 300, rise(two, .5, .72))
      f[0] = s ? [1060, 700 - scroll, first, 1] : [1130 - w, 470 + w * .5, second, 1]
      f[1] = s ? [1190, 680 - scroll, first, 1] : [1130 + w, 470 - w * .5, second, 1]
    }
    const up = rise(type, .06, .24)
    fingers.forEach((e, i) => style(e, { opacity: f[i][2], transform: move(f[i][0], f[i][1], f[i][3]) }))
    chip.style.opacity = window4(steer, .02, .08, .92, 1)
    board.style.transform = `translateY(${((1 - up) * 101).toFixed(2)}%)`
    const letters = Math.floor(seg(type, .28, .84) * (TYPED.length + .99))
    if (letters !== written) {
      written = letters
      desks.forEach(d => { d.text.textContent = TYPED.slice(0, letters) })
      hitKey?.classList.remove('hit')
      hitKey = letters && letters < TYPED.length ? keys[TYPED[letters - 1].toLowerCase()] : null
      hitKey?.classList.add('hit')
    }
    desks.forEach((d, i) => {
      style(d.notes, { transform: `translate3d(${(drag * 260).toFixed(1)}px,${(-drag * 60).toFixed(1)}px,0) scale(${mix(.2, 1, opened).toFixed(3)})`, opacity: seg(opened, 0, .3), visibility: opened ? 'visible' : 'hidden' })
      d.doc.style.transform = `translate3d(0,${-scroll.toFixed(1)}px,0)`
      d.ptr.style.transform = move(ptr[0], ptr[1])
      // Only the tablet's view gets closer, and only the tablet has a keyboard to make room for.
      if (i) { const z = 1 + closer * .75; d.zoom.style.transform = move(1130 * (1 - z), 460 * (1 - z) - up * 300, z) }
    })
  }
  return { size, draw, dark: s => s[0] > .55 }
}
