'use strict';
// Ties the scene to the page: scrolling moves through the chapters, the
// pointer parts the light, holding it makes the corona flare.
(() => {
  // Links to the old one-page site still arrive where they meant to.
  const old = ['meaning', 'architecture', 'benchmarks', 'silent-gavel', 'roadmap', 'developers', 'security'];
  if (old.includes(location.hash.slice(1))) {
    location.replace(`lab.html${location.hash}`);
    return;
  }

  const canvas = document.getElementById('scene');
  const scene = Scene.start(canvas);
  const sections = [...document.querySelectorAll('main section')];
  const words = sections.map((s) => s.querySelector('.words'));
  const dots = [...document.querySelectorAll('.dots a')];
  if (!scene) return;
  document.documentElement.classList.add('live');
  const calm = matchMedia('(prefers-reduced-motion: reduce)');
  const clamp = (x, a, b) => Math.max(a, Math.min(b, x));

  // --- Headings are decrypted when their chapter begins. ---
  const SECRET = '0123456789ABCDEF#%&/+=<>';
  const titles = sections.map((s) => {
    const title = s.querySelector('h1,h2');
    const text = title.textContent;
    title.setAttribute('aria-label', text);
    const shown = document.createElement('span');
    shown.setAttribute('aria-hidden', 'true');
    // Each word keeps its width, so that the lines do not jump.
    const letters = [];
    for (const word of text.split(' ')) {
      const box = document.createElement('span');
      box.style.cssText = 'display:inline-block;white-space:nowrap';
      for (const c of word) {
        const letter = document.createElement('span');
        letter.textContent = c;
        letters.push([letter, c]);
        box.append(letter);
      }
      shown.append(box, ' ');
    }
    title.replaceChildren(shown);
    return {letters, since: -1};
  });
  function decrypt(title, now) {
    if (title.since < 0) return;
    const age = now - title.since;
    let busy = false;
    title.letters.forEach(([letter, c], i) => {
      const done = age > 180 + i * 34;
      busy ||= !done;
      const next = done ? c : SECRET[(Math.floor(age / 50) * 7 + i * 5) % SECRET.length];
      if (letter.textContent !== next) letter.textContent = next;
      letter.style.opacity = done ? '' : .6;
    });
    if (!busy) title.since = -1;
  }

  // --- Where we are: 0 is the first chapter, 1 the second, and so on. ---
  let stops = [];
  function measure() {
    stops = sections.map((s) => s.offsetTop);
    stops.push(document.documentElement.scrollHeight - innerHeight);
  }
  // A chapter rests for the first part of its section, then travels on.
  function place() {
    const y = clamp(scrollY, 0, stops[sections.length]);
    let i = sections.length - 1;
    while (i > 0 && y < stops[i]) i -= 1;
    if (i === sections.length - 1) return i;
    return i + clamp(((y - stops[i]) / (stops[i + 1] - stops[i]) - .28) / .72, 0, 1);
  }

  const pointer = [0, 0];
  const aim = [0, 0];
  let push = 0;
  let wanted = 0;
  let hold = 0;
  let held = false;
  addEventListener('pointermove', (e) => {
    aim[0] = e.clientX / innerWidth * 2 - 1;
    aim[1] = 1 - e.clientY / innerHeight * 2;
    wanted = 1;
  }, {passive: true});
  addEventListener('pointerdown', (e) => {
    held = !e.target.closest('a');
    aim[0] = e.clientX / innerWidth * 2 - 1;
    aim[1] = 1 - e.clientY / innerHeight * 2;
    if (e.pointerType === 'touch') { pointer[0] = aim[0]; pointer[1] = aim[1]; }
    wanted = 1;
  }, {passive: true});
  const release = (e) => { held = false; if (e.pointerType !== 'mouse') wanted = 0; };
  for (const name of ['pointerup', 'pointercancel']) addEventListener(name, release, {passive: true});
  document.addEventListener('pointerleave', () => { wanted = 0; });

  let chapter = -1;
  let current = -1;
  let last = 0;
  let time = 20;
  let slow = 0;
  let frames = 0;
  let waiting = 0;
  function frame(now) {
    waiting = 0;
    const ms = Math.min(100, now - last || 16);
    last = now;
    const goal = place();
    const before = chapter;
    chapter = chapter < 0 || calm.matches ? goal : chapter + (goal - chapter) * (1 - Math.exp(-ms / 150));
    if (Math.abs(goal - chapter) < .0004) chapter = goal;
    const ease = 1 - Math.exp(-ms / 130);
    for (const i of [0, 1]) pointer[i] += (aim[i] - pointer[i]) * ease;
    push += ((calm.matches ? 0 : wanted) - push) * ease;
    hold += ((held && !calm.matches ? 1 : 0) - hold) * (1 - Math.exp(-ms / 420));
    if (!calm.matches) time += ms / 1000 * (1 + hold * 1.5);
    const warp = clamp(Math.abs(chapter - before) / ms * 260, 0, 1);

    words.forEach((w, i) => {
      const off = i - chapter;
      const seen = clamp(1.25 - Math.abs(off) * 3.4, 0, 1);
      w.style.setProperty('--seen', seen.toFixed(3));
      w.style.setProperty('--off', off.toFixed(3));
      w.inert = seen < .05;
    });
    const nearest = Math.round(chapter);
    if (nearest !== current) {
      current = nearest;
      dots.forEach((d, i) => (i === current ? d.setAttribute('aria-current', 'true') : d.removeAttribute('aria-current')));
      if (!calm.matches) titles[current].since = now;
    }
    titles.forEach((t) => decrypt(t, now));
    scene.draw({time, chapter, pointer, push, hold, warp});

    // Fewer lights and pixels where the graphics cannot keep up.
    frames += 1;
    if (frames > 20) slow += ms > 24 ? 1 : -.34;
    if (slow < 0) slow = 0;
    if (slow > 24) { scene.quality -= .15; slow = 0; }
    next();
  }
  function next() {
    // Without motion, one picture for each place is enough.
    if (!waiting && !document.hidden && !(calm.matches && chapter === place() && frames > 2)) waiting = requestAnimationFrame(frame);
  }
  addEventListener('resize', () => { measure(); frames = 0; next(); });
  addEventListener('scroll', next, {passive: true});
  document.addEventListener('visibilitychange', () => { last = 0; next(); });
  canvas.addEventListener('webglcontextlost', () => {
    document.documentElement.classList.remove('live');
    cancelAnimationFrame(waiting);
    waiting = -1;
    words.forEach((w) => { w.inert = false; });
  });
  measure();
  document.fonts?.ready.then(measure);
  // Focus moves the page to its chapter, so that nothing focused is hidden.
  addEventListener('hashchange', next);
  next();
})();
