// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

import { act, start, still } from './scroll.js'
import devices from './scenes/devices.js'
import speed from './scenes/speed.js'
import share from './scenes/share.js'
import home from './scenes/home.js'
import { platforms, finish } from './scenes/ending.js'

const at = name => document.querySelector(`[data-scene=${name}]`)
for (const [name, scene] of Object.entries({ devices, speed, share, home, finish })) act(at(name), scene(at(name)))
for (const el of at('plats').children) act(el, platforms(el))
start()

// The menu on narrow screens.
const nav = document.querySelector('.nav'), burger = nav.querySelector('.burger')
const open = on => { nav.classList.toggle('open', on); burger.setAttribute('aria-expanded', on); document.body.style.overflow = on ? 'hidden' : '' }
burger.addEventListener('click', () => open(!nav.classList.contains('open')))
nav.addEventListener('click', e => { if (e.target.closest('a')) open(false) })
addEventListener('keydown', e => { if (e.key === 'Escape' && nav.classList.contains('open')) { open(false); burger.focus() } })

// Links into a pinned part go to where its picture has arrived, not to where it begins to move.
document.addEventListener('click', e => {
  const a = e.target.closest('a[href^="#"]')
  const to = a && document.querySelector(a.hash)
  if (!to || a.classList.contains('skip')) return
  const long = to.matches('.step') ? .42 : to.matches('.finish') ? 1 : 0
  if (!long) return
  e.preventDefault()
  const r = to.getBoundingClientRect(), H = document.querySelector('.stage').clientHeight
  scrollTo({ top: r.top + scrollY + Math.max(0, r.height - H) * long, behavior: still() ? 'auto' : 'smooth' })
  history.replaceState(null, '', a.hash)
})
