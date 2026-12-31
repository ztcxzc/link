// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

// A photo goes from the PC to the tablet, a line of text comes back.
import { seg, mix, rise, out, window4 } from '../scroll.js'

export default function (el) {
  const $ = q => el.querySelector(q)
  const left = $('.left'), right = $('.right'), file = $('.file'), bar = $('.file i'), text = $('.fly.text'), slot = $('.right .slot'), state = $('.state'), paste = $('.paste'), mark = $('mark'), [faint, full] = el.querySelectorAll('.wire path')
  let W, H, tall, s, A, B, picture, place, marked, target
  function size(w, h, t) {
    [W, H, tall] = [w, h, t]
    s = tall ? Math.min(.86 * W / 900, .27 * H / 600) : Math.min(.41 * W / 900, .54 * H / 600)
    picture = middle(left.querySelector('li svg')); place = middle(slot.querySelector('svg')); marked = middle(mark); marked[1] -= 24; target = middle(paste)
    A = tall ? [W * .46, H * .535] : [W * .25, H * .68]
    B = tall ? [W * .54, H * .84] : [W * .75, H * .68]
  }
  /** A place inside one of the two drawings, on the stage. */
  const on = (c, x, y) => [c[0] + (x - 450) * s, c[1] + (y - 300) * s]
  /** The middle of something inside a drawing, in the drawing's own measure. */
  const middle = e => { const b = e.closest('.slab').getBoundingClientRect(), r = e.getBoundingClientRect(), k = 900 / b.width; return [(r.left + r.width / 2 - b.left) * k, (r.top + r.height / 2 - b.top) * k] }
  function draw([send, copy], enter) {
    const come = out(enter)
    const put = (e, c, d) => { e.style.transform = `translate3d(${(c[0] - 450 * s + (tall ? 0 : d * (1 - come) * W * .3)).toFixed(1)}px,${(c[1] - 300 * s + (tall ? (1 - come) * H * .2 : 0)).toFixed(1)}px,0) scale(${s.toFixed(4)})` }
    put(left, A, -1); put(right, B, 1)
    const from = on(A, ...picture), to = on(B, ...place), lift = tall ? W * .3 : -H * .3
    const curve = (p, q, t) => { const m = tall ? [Math.max(p[0], q[0]) + lift, (p[1] + q[1]) / 2] : [(p[0] + q[0]) / 2, Math.min(p[1], q[1]) + lift], u = 1 - t; return [0, 1].map(i => u * u * p[i] + 2 * u * t * m[i] + t * t * q[i]) }
    const bow = (p, q) => { const m = tall ? [Math.max(p[0], q[0]) + lift, (p[1] + q[1]) / 2] : [(p[0] + q[0]) / 2, Math.min(p[1], q[1]) + lift]; return `M${p}Q${m} ${q}` }
    const t = rise(send, .24, .7), back = on(B, ...marked), field = on(A, ...target), u = rise(copy, .34, .68)
    const second = copy > .02
    faint.setAttribute('d', second ? bow(back, field) : bow(from, to)); full.setAttribute('d', second ? bow(back, field) : bow(from, to))
    for (const p of [faint, full]) p.setAttribute('pathLength', 1000)
    faint.style.strokeDasharray = '2 14'
    faint.style.opacity = second ? window4(copy, .22, .34, .72, .82) : window4(send, .14, .24, .8, .9)
    full.style.strokeDasharray = `${((second ? u : t) * 1000).toFixed(1)} 1100`
    full.style.opacity = (second ? u : t) > .001 ? faint.style.opacity : 0
    const [x, y] = curve(from, to, t), k = mix(s * .56, tall ? .5 : .9, Math.sin(t * Math.PI))
    file.style.transform = `translate3d(${x.toFixed(1)}px,${y.toFixed(1)}px,0) scale(${k.toFixed(3)})`
    file.style.opacity = send > .16 && t < 1 ? 1 : 0
    bar.style.transform = `scaleX(${t.toFixed(3)})`; bar.style.opacity = t > 0 ? 1 : 0
    slot.style.opacity = seg(send, .66, .7)
    state.textContent = send > .78 ? 'Checked, 4.8 MB' : 'Checking'
    mark.style.backgroundSize = `${(rise(copy, .1, .28) * 100).toFixed(1)}% 100%`
    const [tx, ty] = curve(back, field, u)
    text.style.transform = `translate3d(${tx.toFixed(1)}px,${ty.toFixed(1)}px,0) scale(${mix(s * 1.1, tall ? .7 : 1, Math.sin(u * Math.PI)).toFixed(3)})`
    text.style.opacity = window4(copy, .3, .35, .68, .7)
    paste.style.color = copy > .69 ? '' : 'transparent'
  }
  return { size, draw, dark: () => false }
}
