// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

// One second of movement, drawn as often as a screen would show it. Then the way of a single picture.
import { seg, mix, rise, out, clamp, ease } from '../scroll.js'

export default function (el) {
  const $ = q => el.querySelector(q), all = q => [...el.querySelectorAll(q)]
  const canvas = $('canvas'), c = canvas.getContext('2d'), count = $('.count'), number = $('.count b'), pipe = $('.pipe'), on = $('.rail.on'), tile = $('.tile'), names = all('.pipe li')
  const bits = Array.from({ length: 14 }, () => document.createElement('i'))
  $('.bits').append(...bits)
  let W, H, tall, way, left, small
  function size(w, h, t) {
    [W, H, tall] = [w, h, t]
    const d = Math.min(devicePixelRatio || 1, 2)
    canvas.width = W * d; canvas.height = H * d
    c.setTransform(d, 0, 0, d, 0, 0)
    small = tall ? Math.min(.62, W * .24 / 290) : Math.min(1, W * .17 / 290, H * .27 / 206)
    pipe.style.setProperty('--size', small)
    pipe.style.setProperty('--top', tall ? '20vh' : '15vh')
    left = 145 * small
    way = pipe.clientWidth - left * 2
    names.forEach((n, i) => { n.style.left = `${left + way * i / 4}px` })
  }
  /** A ball thrown across the screen, bouncing twice. */
  const path = u => {
    const x = mix(-.06, 1.06, u) * W, k = u < .4 ? (u / .4) * .5 + .5 : u < .78 ? (u - .4) / .38 : (u - .78) / .3
    const high = u < .4 ? .42 : u < .78 ? .3 : .17
    return [x, H * (.62 - 4 * k * (1 - k) * high)]
  }
  function draw([more, chip], enter) {
    const gone = rise(chip, 0, .16)
    c.clearRect(0, 0, W, H)
    if (gone < 1) {
      const a = out(seg(more, .22, .4)), b = out(seg(more, .52, .72)), r = Math.min(W, H) * .034
      const ball = clamp(mix(-.02, 1, seg(more, .04, .98)))
      for (let i = 0; i <= 120; i++) {
        const show = i % 4 === 0 ? 1 : i % 2 === 0 ? a : b
        if (show < .01) continue
        const [x, y] = path(i / 120), past = i / 120 <= ball
        c.globalAlpha = show * (past ? .95 : .22) * (1 - gone)
        c.beginPath(); c.arc(x, y, r * (.45 + .55 * show), 0, 7)
        if (past) { c.fillStyle = '#2563EB'; c.fill(); c.strokeStyle = '#121316' } else c.strokeStyle = '#A9B4C4'
        c.lineWidth = 2; c.stroke()
      }
      // The ball stops where a picture shows it, as on a real screen.
      const per = b > .5 ? 120 : a > .5 ? 60 : 30, [x, y] = path(Math.floor(ball * per) / per)
      c.globalAlpha = 1 - gone; c.fillStyle = '#fff'; c.beginPath(); c.arc(x, y, r * 1.25, 0, 7); c.fill()
      number.textContent = per
    }
    count.style.opacity = (1 - gone) * enter
    count.style.transform = `scale(${mix(.86, 1, out(enter)) + gone * .2})`

    // Recorded, pressed into small pieces, sent, put together, shown.
    pipe.style.opacity = rise(chip, .1, .2)
    pipe.style.visibility = chip > .1 ? 'visible' : 'hidden'
    const t = seg(chip, .18, .84) * 4, at = i => left + way * i / 4
    on.style.transform = `scaleX(${((at(t) - (t ? 0 : left)) / pipe.clientWidth).toFixed(4)})`
    names.forEach((n, i) => { n.style.color = t >= i - .02 && chip > .17 ? '#fff' : '#7C8796' })
    const whole = t < 1 ? 1 : t > 3 ? 1 : Math.max(1 - seg(t, 1, 1.35), seg(t, 2.65, 3))
    const x = t < 1.35 ? at(Math.min(t, 1)) : t < 2.65 ? at(2) : at(Math.max(3, t))
    tile.style.transform = `translate3d(${x.toFixed(1)}px,0,0) scale(${(small * mix(.12, 1, ease(whole))).toFixed(3)})`
    tile.style.opacity = whole > .02 ? 1 : 0
    bits.forEach((b, i) => {
      const own = seg(t, 1 + i * .07, 2 + i * .07)
      b.style.opacity = own > 0 && own < 1 ? 1 : 0
      b.style.transform = `translate3d(${mix(at(1), at(3), ease(own)).toFixed(1)}px,${(Math.sin(own * 3.14) * ((i % 5) - 2) * 46 * small).toFixed(1)}px,0) scale(${mix(.5, 1, small)})`
    })
  }
  return { size, draw, dark: () => true }
}
