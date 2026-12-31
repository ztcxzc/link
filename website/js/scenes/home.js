// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

// What stays outside, and what a line of text looks like on its way.
import { seg, mix, rise, out } from '../scroll.js'

const TEXT = 'See you on platform 4'
const HEX = '0123456789abcdef'

export default function (el) {
  const $ = q => el.querySelector(q)
  const ring = $('.ring'), line = $('.ring circle'), mark = $('.mark'), words = [...el.querySelectorAll('.word')], cipher = $('.cipher')
  const signs = [...TEXT].map(() => document.createElement('i'))
  $('.cipher p').append(...signs)
  let W, H, tall, R, C, sizes
  function size(w, h, t) {
    [W, H, tall] = [w, h, t]
    R = Math.min(W * (tall ? .27 : .2), H * .25)
    C = [W / 2, H * (tall ? .4 : .39)]
    sizes = words.map(e => [e.offsetWidth, e.offsetHeight])
  }
  function draw([stay, lock], enter) {
    const drawn = rise(stay, .02, .3), inside = rise(lock, 0, .24)
    ring.style.transform = `translate3d(${C[0]}px,${C[1]}px,0) scale(${(R / 500 * mix(1, 7, inside)).toFixed(4)})`
    ring.style.opacity = 1 - seg(inside, .5, 1)
    line.style.strokeDashoffset = (1 - drawn).toFixed(4)
    line.style.fillOpacity = drawn
    mark.style.transform = `translate3d(${C[0]}px,${C[1]}px,0) scale(${(R / 190 * mix(1, 2.2, inside)).toFixed(4)})`
    mark.style.opacity = out(enter) * (1 - seg(inside, .1, .5))
    words.forEach((e, i) => {
      // They start inside and have to go.
      const a = e.dataset.at * Math.PI / 180, push = rise(stay, .16 + i * .05, .5 + i * .05), [w, h] = sizes[i]
      const wide = tall ? .98 : 1.95, d = mix(.62, tall ? 1.5 : 1.42, push)
      const x = Math.max(16, Math.min(W - w - 16, C[0] + Math.cos(a) * R * d * wide - w / 2)), y = C[1] + Math.sin(a) * R * d * (tall ? 1.5 : 1.15) - h / 2
      e.style.transform = `translate3d(${x.toFixed(1)}px,${y.toFixed(1)}px,0)`
      e.style.opacity = mix(1, .7, push) * (1 - seg(inside, 0, .4)) * seg(push, .25, .5)
      e.style.setProperty('--cut', rise(stay, .5 + i * .05, .66 + i * .05).toFixed(3))
    })
    cipher.style.opacity = rise(lock, .12, .26)
    const n = signs.length
    signs.forEach((e, i) => {
      const hidden = lock > .28 + i / n * .16 && lock < .64 + i / n * .16
      const c = hidden ? HEX[(i * 7 + Math.floor(lock * 90) * (i % 3 + 1) + i * i) % 16] : TEXT[i]
      if (e.textContent !== c) e.textContent = c
      e.className = hidden ? 'x' : ''
      e.style.width = hidden ? '' : 'auto'
      e.style.whiteSpace = 'pre'
    })
  }
  return { size, draw, dark: () => true }
}
