// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

// The two apps, and the logo that comes together again.
import { seg, mix, rise, out, still } from '../scroll.js'

export function platforms(el) {
  const copy = el.querySelector('.copy'), pics = [...el.querySelectorAll('figure')], pc = el.classList.contains('windows')
  const caption = el.querySelector('figcaption')
  let tall
  return {
    size(w, h, t) { tall = t; if (pc) pics[0].style.transform = tall ? '' : 'translateY(-50%)' },
    draw([t], enter) {
      if (still()) { pics.forEach(p => { p.style.transform = tall ? '' : 'translateY(-50%)' }); if (pc) pics[0].firstElementChild.style.transform = caption.style.opacity = ''; return }
      const come = out(enter), mid = tall ? 0 : -50
      copy.style.transform = `translate3d(0,${((1 - come) * 60).toFixed(1)}px,0)`
      if (pc) {
        caption.style.opacity = seg(t, .32, .46)
        pics[0].firstElementChild.style.transform = `translate3d(${mix(tall ? 0 : 6, tall ? -30 : -4, t).toFixed(2)}%,${((1 - come) * 40).toFixed(2)}%,0) scale(${mix(1.14, tall ? 1 : .94, rise(t, 0, .42)).toFixed(4)})`
      } else {
        pics[0].style.transform = `translate3d(${mix(18, tall ? -10 : 0, out(t)).toFixed(2)}%,${mid}%,0)`
        pics[1].style.transform = `translate3d(0,${(mix(tall ? 60 : 46, tall ? 6 : -42, rise(t, .02, .7)) ).toFixed(2)}%,0)`
      }
    },
    dark: () => pc,
  }
}

export function finish(el) {
  const $ = q => el.querySelector(q), [pc, phone, line, a, b] = ['.p1', '.p2', '.p3', '.d1', '.d2'].map($), h = $('h2'), rest = [$('.gets'), $('.help')]
  return {
    draw([t], enter) {
      if (still()) return
      const k = rise(t * .7 + enter * .3, .14, .62), l = rise(t, .4, .6)
      pc.style.transform = `translateX(${((1 - k) * -90).toFixed(2)}px)`
      phone.style.transform = `translateX(${((1 - k) * 90).toFixed(2)}px)`
      line.style.strokeDashoffset = (1 - l).toFixed(4); line.style.opacity = l > 0 ? 1 : 0
      a.style.transform = `translate(54.1px,47.7px) scale(${out(seg(t, .32, .42)).toFixed(3)}) translate(-54.1px,-47.7px)`
      b.style.transform = `translate(94.2px,71.7px) scale(${out(seg(t, .56, .66)).toFixed(3)}) translate(-94.2px,-71.7px)`
      const say = out(seg(t, .05, .4))
      h.style.transform = `translate3d(0,${((1 - say) * 70).toFixed(1)}px,0)`; h.style.opacity = seg(t, .05, .3)
      rest.forEach((e, i) => { const o = out(seg(t, .3 + i * .15, .6 + i * .15)); e.style.transform = `translate3d(0,${((1 - o) * 60).toFixed(1)}px,0)`; e.style.opacity = o; e.style.visibility = o ? 'visible' : 'hidden' })
    },
    dark: () => true,
  }
}
