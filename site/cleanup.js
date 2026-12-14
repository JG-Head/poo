(() => {
  const audio = document.querySelector("#audio");
  const replay = document.querySelector("#replay");
  const reduced = matchMedia("(prefers-reduced-motion: reduce)");
  const readout = document.querySelector(".readout");

  // Extrude rounded cross sections along local Z. Native links and buttons
  // retain their focus, accessible names and original event handlers.
  for (const key of document.querySelectorAll(".primary, .secondary, .close-cli, .controls button")) {
    const body = document.createElement("span");
    const face = document.createElement("span");
    body.className = "key-body";
    face.className = "key-face";
    face.append(...key.childNodes);
    const depth = parseInt(getComputedStyle(key).getPropertyValue("--depth"), 10);
    for (let z = 1; z < depth; z++) {
      const layer = document.createElement("i");
      layer.style.transform = "translateZ(" + z + "px)";
      body.append(layer);
    }
    body.append(face);
    key.classList.add("key");
    key.append(body);
  }

  // Percent coordinates on the illustrated chassis. Sizes are demo GB in tenths.
  const laptop = [
    { x: 5, y: 11, width: 15, size: 12, name: "top left splatter" },
    { x: 18.6, y: 34, width: 14, size: 84, name: "left fan", fan: 0, shape: "pile", mood: "smile" },
    { x: 35, y: 76, width: 10, size: 31, name: "left battery", shape: "drop", mood: "angry" },
    { x: 6, y: 87, width: 12, size: 7, name: "bottom left splatter" },
    { x: 50, y: 50, width: 12, size: 68, name: "SSD", shape: "puff", mood: "surprised" },
    { x: 94, y: 12, width: 13, size: 9, name: "top right splatter" },
    { x: 81.5, y: 34, width: 12, size: 39, name: "right fan", fan: 1, shape: "curl", mood: "angry" },
    { x: 65, y: 77, width: 8.5, size: 22, name: "right battery", shape: "pile", mood: "laugh" },
    { x: 94, y: 88, width: 16, size: 12, name: "bottom right splatter" }
  ];
  // A loose mound. Pack each row edge to edge, varying the silhouettes
  // and widths without making the navigation participate in the layout.
  const scatter = [
    ["curl", "laugh", 73], ["drop", "smile", 47], ["pile", "angry", 99],
    ["puff", "surprised", 65], ["curl", "smile", 85], ["pile", "laugh", 48],
    ["drop", "angry", 62], ["pile", "smile", 78], ["puff", "laugh", 90],
    ["curl", "angry", 66], ["drop", "surprised", 43], ["pile", "smile", 91],
    ["curl", "laugh", 59], ["pile", "surprised", 76], ["puff", "angry", 58],
    ["curl", "smile", 79], ["drop", "laugh", 55], ["pile", "smile", 81],
    ["puff", "angry", 61], ["curl", "surprised", 92], ["pile", "laugh", 65],
    ["drop", "smile", 48], ["pile", "angry", 82], ["curl", "laugh", 58]
  ].map(([shape, mood, width]) => ({shape, mood, width}));

  function packFooter(zone, targets, addTarget) {
    const width = zone.clientWidth;
    const wide = matchMedia("(min-width: 941px)").matches;
    const available = (document.documentElement.clientWidth - width) / 2;
    const inset = wide ? 0 : 36;
    const inner = width - inset * 2;
    const bottom = zone.clientHeight - 12;
    const storyTop = document.querySelector(".story p:last-child").getBoundingClientRect().top;
    const top = wide ? Math.max(-215, storyTop - zone.getBoundingClientRect().top) : 75;

    function place(target, x, y, size) {
      const {button} = target;
      target.parked = false;
      button.hidden = button.disabled;
      button.style.left = x + "px";
      button.style.top = y + "px";
      button.style.width = size + "px";
    }

    function row(start, end, center, span, base) {
      const items = targets.slice(start, end);
      const scale = span / items.reduce((sum, item) => sum + item.spot.width, 0);
      let x = center - span / 2;
      for (const item of items) {
        const size = item.spot.width * scale;
        place(item, x + size / 2, base - size * .43, size);
        x += size;
      }
    }
    // On laptop-width screens the gutters are too thin for a bank.
    // Round the bottom corners into one shallow U below the links.
    if (wide && available < 150) {
      const corner = Math.min(available - 5, 62);
      const inset = width * .116;
      const start = Math.min(100, available * .53);
      const arc = [
        [-start + 3, 16, corner * .83],
        [-start, 50, corner * .78],
        [-start + 1, 84, corner * .74],
        [-start * .42, 122, 42],
        [inset * .23, 145, inset * .47],
        [inset * .7, 165, inset * .57]
      ];
      for (const [side, lane] of [...zone.querySelectorAll(".side-lane")].entries()) {
        const x0 = side ? width : -available;
        lane.style.cssText = `left:${x0}px;top:0;width:${available}px;height:${bottom}px`;
        arc.forEach(([x, y, size], i) => {
          place(targets[side * 6 + i], side ? width - x : x, y, size);
        });
      }
      row(12, 24, width / 2, width - 2 * inset, 206);
      for (const target of targets.slice(12, 24)) {
        const style = target.button.style;
        const distance = (parseFloat(style.left) - width / 2) / (width / 2);
        style.top = parseFloat(style.top) - 20 * distance ** 2 + "px";
      }
      // Keep the curve as the top edge of a second, tightly packed row.
      // Its base reaches into the corners without moving the link row.
      let used = scatter.length;
      function extra() {
        if (!targets[used]) addTarget(scatter[(used * 7 + 3) % scatter.length], used);
        return targets[used++];
      }
      const span = width + 2 * available - 12;
      const columns = Math.round(span / 66);
      const first = used;
      for (let i = 0; i < columns; i++) extra();
      row(first, used, width / 2, span, bottom);
      for (let side = 0; side < 2; side++) {
        const corner = (x, y, size) => place(extra(), side ? width - x : x, y, size);
        const outer = -available + 5;
        const inner = inset * .43;
        const n = Math.max(2, Math.round((inner - outer) / 47));
        const step = (inner - outer) / n;
        for (let i = 0; i < n; i++) {
          corner(outer + step * (i + .5), 192 - 9 * Math.cos(i * Math.PI / n), step);
        }
        corner(outer + 17, 147, 34);
        if (available > 80) corner(-available * .42, 157, 44);
        if (available > 108) {
          for (let i = 0; i < 3; i++) corner(outer + 21, 54 + i * 32, 38);
        }
      }
      for (const target of targets.slice(used)) {
        target.parked = target.button.hidden = true;
      }
      return;
    }
    if (wide) {
      row(0, 16, width / 2, width, bottom);
      row(16, 24, width * .394, width * .51, bottom - width * .054);
    } else if (width >= 540) {
      row(0, 13, width / 2, inner, bottom);
      row(13, 24, inset + inner * .47, inner * .84, bottom - width * .067);
    } else {
      row(0, 9, width / 2, inner, bottom);
      row(9, 17, inset + inner * .47, inner * .89, bottom - width * .094);
      row(17, 24, inset + inner * .54, inner * .77, bottom - width * .19);
    }

    // Use the actual gutters. Grow the banks outwards on large displays,
    // and leave a narrow trail on screens without room for a second column.
    const gutter = wide ? Math.min(available - 13, 420) : inset;
    const layers = wide ? Math.round((bottom - top) / Math.min(60, gutter * .9)) : width < 540 ? 4 : 3;
    const step = (bottom - top) / layers;
    let index = scatter.length;
    const lanes = zone.querySelectorAll(".side-lane");
    for (let side = 0; side < 2; side++) {
      const edge = wide ? -gutter - 9 : 0;
      const start = side ? width - edge - gutter : edge;
      lanes[side].style.cssText = `left:${start}px;top:${top}px;width:${gutter}px;height:${bottom-top}px`;
      for (let layer = 0; layer < layers; layer++) {
        const slope = layer / (layers - 1);
        const span = Math.max(Math.min(gutter, 58), gutter * (1 - slope ** 1.55 * .6));
        const count = Math.max(1, Math.round(span / (layer % 2 === side ? 69 : 80)));
        const weights = [];
        for (let j = 0; j < count; j++) {
          const variant = scatter[((index + j) * 5 + 1) % scatter.length];
          if (!targets[index + j]) addTarget(variant, index + j);
          weights.push(variant.width + 46);
        }
        const scale = span / weights.reduce((a, b) => a + b);
        let offset = 0;
        for (const weight of weights) {
          const cell = weight * scale;
          const size = Math.min(cell, step * (count === 1 ? .52 + weight / 230 : 1.55));
          const x = edge + offset + cell / 2;
          const y = bottom - layer * step - size * .43;
          place(targets[index++], side ? width - x : x, y, size);
          offset += cell;
        }
      }
    }
    // Preserve the collected state across resizes.
    for (; index < targets.length; index++) {
      targets[index].parked = true;
      targets[index].button.hidden = true;
    }
  }

  const eyes = '<g class="eyes"><ellipse cx="36" cy="63" rx="5" ry="6.5"/><ellipse cx="64" cy="63" rx="5" ry="6.5"/><g fill="white"><circle cx="37.5" cy="61" r="1.8"/><circle cx="65.5" cy="61" r="1.8"/></g></g>';
  const faces = {
    smile: eyes + '<path d="M44 72Q50 79 56 72" fill="none" stroke="#281622" stroke-width="3.5" stroke-linecap="round"/>',
    laugh: '<path d="M30 65Q36 54 42 65M58 65Q64 54 70 65" stroke="#281622" stroke-linecap="round" stroke-width="4" fill="none"/><path d="M42 69H58C57 82 43 82 42 69"/>',
    surprised: eyes + '<ellipse cx="50" cy="73" rx="4.3" ry="5"/>',
    angry: eyes + '<path d="M27 53L43 59M73 53L57 59M43 76Q50 68 57 76" fill="none" stroke="#26121b" stroke-width="4.8" stroke-linecap="round"/><path d="M70 28l-1 6-6 1m12-5v6l6 1m-18 4 6-1 1 6m6 0-1-5 5-1" stroke="var(--temper, #ff7052)" stroke-width="3" stroke-linecap="round" fill="none"/>'
  };

  // A filtered rush of air under the pointer and a different pitched bubble
  // on each pickup. Start the audio context only from a user gesture.
  let context, output, noise, motor;
  function soundContext() {
    if (audio.getAttribute("aria-pressed") === "false" || !window.AudioContext) return;
    if (!context) {
      context = new AudioContext();
      context.addEventListener("statechange", () => {
        if (context.state === "running" && pendingPop && inView && !document.hidden) armPop(120);
      });
      output = context.createGain();
      output.connect(context.destination);
    }
    if (context.state === "suspended" || context.state === "interrupted") context.resume().catch(() => {});
    return context;
  }

  function noiseBuffer(ctx) {
    if (!noise) {
      noise = ctx.createBuffer(1, ctx.sampleRate, ctx.sampleRate);
      const samples = noise.getChannelData(0);
      for (let i = 0; i < samples.length; i++) samples[i] = Math.random() * 2 - 1;
    }
    return noise;
  }

  // Short alternating strokes. Reuse one choir recording across a whole
  // sweep, even if the brush cleans several characters in the same frame.
  const choir = new Audio("audio/choir.mp3");
  choir.preload = "auto";
  choir.volume = .61;
  const strokes = new Set();
  let nextStroke = 0, forward = false;
  function brush() {
    const ctx = soundContext();
    if (!ctx || ctx.currentTime < nextStroke) return;
    const now = ctx.currentTime;
    nextStroke = now + .115;
    forward = !forward;
    const source = ctx.createBufferSource();
    source.buffer = noiseBuffer(ctx);
    const bristles = ctx.createBiquadFilter();
    bristles.type = "bandpass";
    bristles.Q.value = .85;
    bristles.frequency.setValueAtTime(forward ? 1200 : 3800, now);
    bristles.frequency.exponentialRampToValueAtTime(forward ? 4200 : 1050, now + .115);
    const level = ctx.createGain();
    level.gain.setValueCurveAtTime(new Float32Array([0,.052,.14,.092,.125,.074,.086,.042,.026,0]), now, .142);
    source.connect(bristles).connect(level).connect(output);
    strokes.add(source);
    source.onended = () => strokes.delete(source);
    source.start(now, Math.random() * .8, .15);
  }

  function vacuum() {
    const ctx = soundContext();
    if (!ctx || motor) return;
    const source = ctx.createBufferSource(), filter = ctx.createBiquadFilter(), gain = ctx.createGain();
    source.buffer = noiseBuffer(ctx);
    source.loop = true;
    filter.type = "bandpass";
    const now = ctx.currentTime;
    filter.frequency.setValueAtTime(320, now);
    filter.frequency.exponentialRampToValueAtTime(1450, now + .23);
    gain.gain.setValueAtTime(0, now);
    gain.gain.linearRampToValueAtTime(.1, now + .075);
    source.connect(filter).connect(gain).connect(output);
    source.start(now);
    motor = () => {
      filter.frequency.setTargetAtTime(300, ctx.currentTime, .065);
      gain.gain.setTargetAtTime(0, ctx.currentTime, .04);
      source.stop(ctx.currentTime + .2);
      motor = null;
    };
  }

  function note(hz, end, delay = 0, duration = .15, wave = "sine") {
    const ctx = soundContext();
    if (!ctx) return;
    const tone = ctx.createOscillator(), volume = ctx.createGain();
    tone.type = wave;
    const at = ctx.currentTime + delay;
    tone.frequency.setValueAtTime(hz, at);
    tone.frequency.exponentialRampToValueAtTime(end, at + duration * .55);
    volume.gain.setValueAtTime(0, at);
    volume.gain.linearRampToValueAtTime(.16, at + .009);
    volume.gain.exponentialRampToValueAtTime(.0001, at + duration);
    tone.connect(volume).connect(output);
    tone.start(at);
    tone.stop(at + duration);
    return () => {
      // Also silence tones scheduled for a future start.
      const now = ctx.currentTime;
      if (now >= at + duration) return;
      volume.gain.cancelScheduledValues(now);
      volume.gain.setTargetAtTime(0, now, .004);
      tone.stop(now + .02);
    };
  }
  // Two short, distinct contact sounds, cached for every subsequent tap.
  const clicks = new Map();
  function clickSound(release = false, delay = 0) {
    const ctx = soundContext();
    if (!ctx) return;
    const pitch = release ? 570 : 355;
    if (!clicks.has(pitch)) {
      const buffer = ctx.createBuffer(1, Math.ceil(ctx.sampleRate * .09), ctx.sampleRate);
      const samples = buffer.getChannelData(0);
      for (let i = 0; i < samples.length; i++) {
        const t = i / ctx.sampleRate, phase = 2 * Math.PI * t;
        const body = Math.sin((pitch + 200 * Math.exp(-180*t)) * phase) * Math.exp(-88*t);
        const overtone = .55 * Math.sin(2.02 * pitch * phase) * Math.exp(-144*t);
        const contact = (Math.random() * 2 - 1) * Math.exp(-440*t);
        samples[i] = (body + overtone + contact) * (1 - Math.exp(-1300*t)) * (release ? .05 : .085);
      }
      clicks.set(pitch, buffer);
    }
    const source = ctx.createBufferSource();
    source.buffer = clicks.get(pitch);
    source.connect(output);
    source.start(ctx.currentTime + delay);
  }

  // Keep the cap down long enough to see even on a quick tap.
  for (const control of document.querySelectorAll("a, button:not(.founder)")) {
    let timer;
    function press() {
      clickSound();
      if (!control.classList.contains("key")) return;
      clearTimeout(timer);
      control.classList.add("pressed");
      timer = setTimeout(() => control.classList.remove("pressed"), 115);
    }
    control.addEventListener("pointerdown", e => {
      if (e.isPrimary && e.button === 0) press();
    });
    control.addEventListener("click", e => {
      if (e.detail === 0) press();
      clickSound(true, e.detail === 0 ? .075 : 0);
    });
  }

  function bell(hz, delay = 0) {
    const ctx = soundContext();
    if (!ctx) return;
    const at = ctx.currentTime + delay;
    for (const [ratio, amplitude] of [[1,.055], [2.015,.015], [3.99,.008]]) {
      const tone = ctx.createOscillator(), level = ctx.createGain();
      tone.frequency.value = hz * ratio;
      level.gain.setValueAtTime(0, at);
      level.gain.linearRampToValueAtTime(amplitude, at + .02);
      level.gain.exponentialRampToValueAtTime(.0001, at + 1);
      tone.connect(level).connect(output);
      tone.start(at);
      tone.stop(at + 1);
    }
  }
  // One soft whoosh when the app preview slides into view after playing.
  const reveal = new IntersectionObserver(([entry]) => {
    if (entry.intersectionRatio < .4 || !context || reduced.matches) return;
    const ctx = soundContext();
    if (!ctx || ctx.state !== "running") return;
    reveal.disconnect();
    const air = ctx.createBufferSource(), filter = ctx.createBiquadFilter(), level = ctx.createGain();
    air.buffer = noiseBuffer(ctx);
    filter.type = "bandpass";
    filter.frequency.value = 900;
    filter.Q.value = .7;
    level.gain.setValueCurveAtTime(new Float32Array([0,.008,.05,.075,.05,.008,0]), ctx.currentTime, .62);
    air.connect(filter).connect(level).connect(output);
    air.start(ctx.currentTime, 0, .63);
  }, {threshold: .4});
  reveal.observe(document.querySelector(".product"));

  const heading = document.querySelector(".story-heading");
  const founder = heading.querySelector(".founder");
  const squishFile = fetch("audio/squish.wav")
    .then(response => response.ok ? response.arrayBuffer() : null)
    .catch(() => null);
  let squish, popTimer, pendingPop = false, inView = false;

  function armPop(delay) {
    pendingPop = false;
    clearTimeout(popTimer);
    heading.classList.remove("popped");
    const ctx = soundContext();
    if (ctx) squish ??= squishFile.then(bytes => bytes && ctx.decodeAudioData(bytes)).catch(() => null);
    popTimer = setTimeout(() => {
      heading.classList.add("popped");
      if (reduced.matches) hatSound();
      else popTimer = setTimeout(hatSound, 270);
    }, delay);
  }

  async function hatSound() {
    const ctx = soundContext();
    if (!ctx) return;
    const buffer = await squish;
    if (!buffer || !inView || document.hidden || !heading.classList.contains("popped") ||
        audio.getAttribute("aria-pressed") === "false") return;
    if (ctx.state !== "running") {
      pendingPop = true;
      return;
    }
    const source = ctx.createBufferSource();
    const volume = ctx.createGain();
    volume.gain.value = .725;
    source.buffer = buffer;
    source.connect(volume).connect(output);
    source.start();
  }

  // Scroll alone may leave audio suspended. Replay the whole pop in sync
  // when audio becomes available, only while Mo is still on screen.
  function unlockSound() {
    if (context?.state !== "running") soundContext();
  }
  for (const event of ["pointerdown", "touchend", "keydown", "click"]) {
    window.addEventListener(event, unlockSound, { passive: true, capture: true });
  }
  founder.onclick = () => armPop(120);
  const storyReveal = new IntersectionObserver(entries => {
    for (const entry of entries) {
      inView = entry.isIntersecting;
      if (inView) armPop(1000);
      else {
        pendingPop = false;
        clearTimeout(popTimer);
        heading.classList.remove("popped");
      }
    }
  });
  storyReveal.observe(heading);

  const scale = [392, 440, 494, 523, 587, 659, 784];
  document.querySelector("#clean").addEventListener("cleanstep", e => {
    if (e.detail === scale.length) [523, 659, 784, 1047].forEach((hz, i) => bell(hz, i * .075));
    else if (!reduced.matches) bell(scale[e.detail]);
  });

  audio.onclick = () => {
    const enabled = audio.getAttribute("aria-pressed") === "false";
    audio.setAttribute("aria-pressed", String(enabled));
    audio.title = enabled ? "Mute sound effects" : "Enable sound effects";
    if (output) output.gain.setTargetAtTime(enabled ? 1 : 0, context.currentTime, .008);
    if (enabled) note(430, 800);
    else { pendingPop = false; choir.pause(); song.pause(); }
  };

  // An angel keeps the original silhouette. The brown target can then
  // respawn independently, even if a new round starts during a flight.
  function makeAngel(shape) {
    const angel = document.createElement("span");
    angel.className = "angel";
    angel.setAttribute("aria-hidden", "true");
    angel.innerHTML = `<svg viewBox="0 0 100 100" style="--icing:url(#vanilla)">
      <g class="wings">
        <g class="wing"><use href="#feathers"/></g>
        <g transform="translate(100 0) scale(-1 1)"><g class="wing"><use href="#feathers"/></g></g>
      </g>
      <use href="#${shape}"/>
      <path d="M30 62q6 9 12 0m16 0q6 9 12 0M44 72q6 6 12 0" stroke="#33264c" fill="none" stroke-width="3.5" stroke-linecap="round"/>
      <use href="#halo" class="halo"/>
    </svg>`;
    return angel;
  }

  function releaseAngel(button, spot, width) {
    const angel = makeAngel(spot.shape);
    angel.style.cssText = button.style.cssText;
    button.hidden = true;
    button.parentNode.append(angel);
    const side = parseFloat(button.style.left) < width / 2 ? 1 : -1;
    const frames = reduced.matches ? [{opacity:1}, {opacity:1, offset:.7}, {opacity:0}] :
      [
        [0, 0, 0, .92], [.1, 0, -11, 1.14], [.22, 4, -18, 1.05],
        [.41, 30, -85, 1.12], [.62, 8, -155, .98],
        [.8, 39, -244, .85], [1, 63, -360, .54]
      ].map(([offset, x, y, scale]) => ({
        offset, opacity: offset < .8 ? 1 : offset === .8 ? .88 : 0,
        transform: `translate(-50%, -50%) translate3d(${side*x}px, ${y}px, 0) scale(${scale})`,
        easing: "ease-in-out"
      }));
    angel.animate(frames, reduced.matches ? 750 : 2150).onfinish = () => angel.remove();
  }

  const health = document.querySelector(".health");
  const disk = health.querySelector(".disk");
  const meter = health.querySelector(".meter");
  meter.setAttribute("aria-valuemax", laptop.length);
  for (const spot of laptop) meter.append(document.createElement("i"));

  // Reactions briefly override the score's resting expression.
  const gaze = disk.querySelector(".disk-gaze");
  let reactionTimer, bounce;
  function react(face, duration = 350) {
    clearTimeout(reactionTimer);
    diskButton.classList.remove("thankful");
    diskButton.querySelectorAll(".gift").forEach(el => el.remove());
    disk.dataset.face = face;
    bounce?.cancel();
    if (duration) {
      reactionTimer = setTimeout(() => {
        diskButton.classList.remove("thankful");
        disk.dataset.face = health.dataset.mood;
      }, duration);
    }
    if (!duration || reduced.matches) return;
    if (face === "angry") {
      bounce = disk.animate([0,-4,4,-3,3,0].map(x => ({
        transform: `translateX(${x}px) rotate(${x}deg)`
      })), {duration: 320, easing: "ease-in-out"});
      return;
    }
    const big = face === "cheer" || face === "love";
    const tilt = face === "alarm" ? 9 : -7;
    bounce = disk.animate([
      { transform: "none" },
      { transform: `translateY(${big ? -9 : -4}px) rotate(${tilt}deg)` },
      { transform: "scale(1.08,.92)" },
      { transform: "none" }
    ], { duration: big ? 510 : 300, easing: "ease-out" });
  }
  const diskButton = health.querySelector(".disk-button");
  // The full disk sends up two handfuls of hearts and tiny computer parts.
  const gifts = {
    heart: '<path fill="#ff7894" d="M12 21C-7 9 6-2 12 7C18-2 31 9 12 21Z"/><path stroke="white" d="M6 10Q6 8 8 8"/>',
    folder: '<path fill="#ffa640" d="M2 6Q2 4 4 4H10L13 7H20Q22 7 22 9V19H2Z"/><path fill="#ffda6d" d="M2 10H22V18Q22 20 20 20H4Q2 20 2 18Z"/>',
    drive: '<path fill="#9aa6c5" d="M2 14V18Q2 21 5 21H19Q22 21 22 18V14Z"/><path fill="#edf4ff" d="M2 14L4 6Q4 4 7 4H17Q20 4 20 6L22 14Q22 17 19 17H5Q2 17 2 14Z"/><path d="M8 10V11M16 10V11M11 13Q12 15 13 13"/>',
    chip: '<path d="M7 2v20M12 2v20M17 2v20M2 7h20M2 12h20M2 17h20"/><rect x="4" y="4" width="16" height="16" rx="3" fill="#55c3a0"/><rect x="8" y="8" width="8" height="8" rx="2" fill="#ffe393"/>',
    file: '<path fill="#fff7db" d="M5 2H14L20 8V22H5Z"/><path fill="#a4d6ff" d="M14 2V8H20"/><path d="M9 12H16M9 16H14"/>'
  };
  function makeGift(parent, kind) {
    const gift = document.createElement("span");
    gift.className = "gift";
    gift.setAttribute("aria-hidden", "true");
    gift.innerHTML = `<svg viewBox="0 0 24 24" stroke="#542e28" stroke-width="1.8" stroke-linejoin="round" stroke-linecap="round">${gifts[kind]}</svg>`;
    parent.append(gift);
    return gift;
  }

  function thankYou() {
    react("love", 1700);
    diskButton.classList.add("thankful");
    [659, 784, 988, 1319, 1568].forEach((pitch, i) => bell(pitch, i * .085));
    if (reduced.matches) return;
    bounce.cancel();
    bounce = disk.animate(["none", "scale(1.18) translateY(-7px)", "scale(.94)",
      "scale(1.14) translateY(-5px)", "none"].map(transform => ({transform})),
      {duration: 640, easing: "ease-in-out"});
    const mobile = innerWidth < 640;
    const pieces = ["heart", "chip", "heart", "file", "heart", "heart", "chip", "heart", "file", "heart"];
    pieces.forEach((kind, i) => {
      const gift = makeGift(diskButton, kind);
      const lane = (i % 5) - 2 + (i < 5 ? -.24 : .24);
      const dx = mobile ? 60 + lane * 46 : lane * 74;
      const height = (mobile ? 100 : 142) - Math.abs(lane) * 26 + (i < 5 ? 25 : 0);
      const frames = Array.from({length: 13}, (_, j) => {
        const t = j / 12;
        const y = -4 * height * t * (1-t) + 44*t;
        return {
          transform: `translate(${dx*t}px,${y}px) rotate(${lane*25*t}deg) scale(${Math.min(1,t*6)*(i%3 ? .84 : 1.16)})`,
          opacity: Math.min(1, (1-t)*4)
        };
      });
      gift.animate(frames, {duration: 1050, delay: i*37, fill: "backwards"}).onfinish = () => gift.remove();
    });
  }
  // A little air underneath a rubbery, fluttering whistle. Fade both out
  // together when the disk starts giving out gifts.
  function balloonSound() {
    const ctx = soundContext();
    if (!ctx) return;
    const now = ctx.currentTime;
    const air = ctx.createBufferSource(), filter = ctx.createBiquadFilter();
    air.buffer = noiseBuffer(ctx);
    air.loop = true;
    filter.type = "bandpass";
    filter.frequency.value = 1550;
    const reed = ctx.createOscillator(), level = ctx.createGain();
    reed.type = "triangle";
    const pitches = Float32Array.from({length: 430}, (_, i) => {
      const t = i / 429;
      return 670 + 290 * Math.sin(13*t) + 95 * Math.sin(152*t) - 280*t;
    });
    reed.frequency.setValueCurveAtTime(pitches, now, 1.35);
    level.gain.setValueAtTime(0, now);
    level.gain.linearRampToValueAtTime(.059, now + .025);
    air.connect(filter).connect(level);
    reed.connect(level).connect(output);
    air.start(now);
    reed.start(now);
    return () => {
      const end = ctx.currentTime;
      level.gain.cancelScheduledValues(end);
      level.gain.setTargetAtTime(0, end, .016);
      air.stop(end + .08);
      reed.stop(end + .08);
    };
  }

  const cherub = document.querySelector(".cherub");
  const kissSounds = [];
  function hideCherub() {
    cherub.hidden = true;
    cherub.getAnimations().forEach(animation => animation.cancel());
    cherub.querySelectorAll(".gift").forEach(heart => heart.remove());
    for (const stop of kissSounds.splice(0)) stop();
  }
  const cli = document.querySelector(".cli");
  cli.addEventListener("dismissed", hideCherub);
  cli.addEventListener("copied", () => {
    hideCherub();
    cherub.hidden = false;
    if (!reduced.matches) {
      cherub.animate([{opacity: 0, transform: "translateY(25px)"}, {opacity: 1, offset: .12}, {opacity: 1, offset: .87},
        {opacity: 0, transform: "translateY(-12px)"}], {duration: 2650, fill: "backwards"});
    }
    [0, 1, 2].forEach(i => {
      const heart = makeGift(cherub, "heart");
      const delay = 290 + i*515;
      const dx = (i+1)*22, dy = -33-i*13;
      if (reduced.matches) heart.style.transform = `translate(${dx}px,${dy}px)`;
      else heart.animate([
        {transform: "scale(0)", opacity: 0},
        {transform: "translate(24px,-6px) scale(1)", opacity: 1, offset: .24},
        {transform: `translate(${dx+34}px,${dy}px) scale(1.3)`, opacity: 1, offset: .7},
        {transform: `translate(${dx+42}px,${dy-22}px) scale(.6)`, opacity: 0}
      ], {duration: 1080, delay, fill: "both"});
      const stop = note(580+i*95, 1180+i*115, delay/1000, .1);
      if (stop) kissSounds.push(stop);
    });
  });

  // Keep the release link native. The little chorus plays over the page
  // independently of how long the download takes.
  const song = new Audio("audio/celebrate.mp3");
  song.preload = "none";
  song.volume = .42;
  const chorus = document.querySelector(".chorus");
  let songTimer;
  function stopSong() {
    clearTimeout(songTimer);
    song.pause();
    chorus.replaceChildren();
  }
  document.querySelector(".primary").addEventListener("click", () => {
    stopSong();
    interrupt();
    if (soundContext()) {
      song.currentTime = 0;
      song.play().catch(() => {});
    }
    const w = innerWidth, h = innerHeight;
    const size = Math.min(96, Math.max(48, w*.09), h*.13);
    const colors = ["#ffdb78", "#ffacc3", "#9addff", "#adedd2", "#d3b8ff"];
    // Joined partners share one pivot at their hands. The others skip
    // around each other in opposite phases.
    const pairs = [[.25,.2], [.8,.26], [.5,.49], [.18,.68], [.68,.82]];
    if (w > 760) pairs.push([.5,.79], [.78,.53], [.51,.15], [.23,.46]);
    pairs.forEach(([x,y], i) => {
      const joined = i%2 === 0;
      for (const sign of joined ? [0] : [-1,1]) {
        const singer = document.createElement("span");
        const width = size * (i === 2 ? 1.42 : .85 + (i+sign+2)%3 * .11);
        const gap = size * .59;
        const cx = w*x, cy = h*y;
        const side = x < .4 || x > .6;
        const entranceX = side ? (x < .4 ? -cx-width : w-cx+width) : sign*gap;
        const entranceY = side ? sign*gap : (y < .3 ? -cy-width : h-cy+width);
        singer.style.cssText = `width:${width}px;left:${cx-width/2}px;top:${cy-width/2}px;--shell:${colors[(i+sign+2)%5]};--beat:${i%2 ? -.2 : 0}s`;
        if (joined) {
          singer.className = "partners";
          singer.style.width = width * 162/86 + "px";
          singer.style.left = cx-width*81/86 + "px";
          singer.innerHTML = `<svg viewBox="0 0 162 86">
            <g class="partner"><use href="#singer" width="86" height="86"/></g>
            <g class="partner"><use href="#singer" x="76" width="86" height="86" style="--shell:${colors[(i+1)%5]}"/></g>
            <path fill="#ff7395" stroke="#4c2821" stroke-width="2" d="M81 42C63 30 76 23 81 30C86 23 99 30 81 42Z"/>
          </svg>`;
        } else {
          singer.innerHTML = '<svg viewBox="0 0 86 86"><use href="#singer"/></svg>';
        }
        chorus.append(singer);
        if (reduced.matches) {
          singer.style.transform = `translateX(${sign*gap}px)`;
          continue;
        }
        if (joined) {
          const delay = (i%3)*65;
          singer.querySelectorAll(".partner").forEach((partner, j) => {
            const dir = j ? 1 : -1;
            const start = (j ? w-cx+width : -cx-width)*86/width;
            const outside = `translate(${start}px,${dir*60}px) rotate(${dir*20}deg)`;
            partner.style.transformOrigin = (j ? 119 : 43) + "px 37px";
            // The center pair stacks up for two spins, then rejoins hands.
            const stunt = j ? [
              [.34, "none"], [.42, "translate(-19px,-99px) rotate(180deg)"],
              [.49, "translate(-38px,-61px) rotate(360deg)"],
              [.69, "translate(-38px,-61px) rotate(360deg)"],
              [.75, "translate(-12px,-94px) rotate(195deg)"], [.82, "none"]
            ] : [[.34,"none"], [.49,"translateX(38px)"], [.69,"translateX(38px)"], [.82,"none"]];
            partner.animate([
              {transform: outside},
              {transform: `translateX(${dir*25}px) rotate(${-dir*14}deg)`, offset: .15},
              {transform: "none", offset: .23},
              ...(i === 2 ? stunt.map(([offset,transform]) => ({offset,transform})) : []),
              {transform: "none", offset: .88},
              {transform: outside}
            ], {duration: 4460, delay, fill: "both", easing: "linear"});
          });
          if (i === 2) {
            singer.style.zIndex = 1;
            singer.animate([{transform: "rotateY(0)"}, {transform: "rotateY(720deg)"}],
              {duration: 890, delay: delay+2190, easing: "ease-in-out"});
          }
          singer.querySelector("path").animate([
            {opacity: 0, offset: 0}, {opacity: 1, offset: .045},
            ...(i === 2 ? [{offset: .16, opacity: 1}, {offset: .19, opacity: 0},
              {offset: .88, opacity: 0}, {offset: .9, opacity: 1}] : []),
            {opacity: 1, offset: .94}, {opacity: 0}
          ], {duration: 3030, delay: 960+delay, fill: "both"});
          continue;
        }
        const step = (offset, dx, dy, tilt) => ({
          offset, transform: `translate(${dx}px,${dy}px) rotate(${tilt}deg)`
        });
        const frames = [step(0, entranceX, entranceY, sign*28)];
        for (let j = 0; j <= 24; j++) {
          const angle = Math.PI * j/12;
          const drift = Math.sin(angle)*Math.min(w*.07,100);
          const dx = sign*gap*Math.cos(angle) + (i%2 ? drift : -drift);
          const dy = sign*gap*Math.sin(angle) + Math.sin(angle*2)*size*.25;
          frames.push(step(.14+.7*j/24, dx, dy, -sign*15*Math.cos(angle)));
        }
        frames.push(step(1, entranceX, entranceY, -sign*20));
        singer.animate(frames, {duration: 4450, delay: (i%3)*90, fill: "both"});
      }
    });
    songTimer = setTimeout(stopSong, 4680);
  });
  window.addEventListener("keydown", e => { if (e.key === "Escape") stopSong(); });

  const inferno = document.querySelector(".inferno");
  const shower = document.querySelector(".shower");
  const machine = document.querySelector(".machine");
  let taps = 0, cooldown, releaseTimer, showerTimer, stopAir, flight;

  // Scatter in loose cells to reach all four edges, even on an ultrawide.
  function showerGifts(originX, originY) {
    const w = innerWidth, h = innerHeight;
    const pitch = Math.max(w < 600 ? 59 : 88, Math.sqrt(w*h/190));
    const cols = Math.ceil(w/pitch), rows = Math.ceil(h/pitch);
    const gifts = ["heart", "chip", "heart", "drive", "heart", "file", "folder", "heart"];
    const pieces = document.createDocumentFragment();
    for (let row = 0; row < rows; row++) {
      for (let col = 0; col < cols; col++) {
        const x = (col + .22 + Math.random() * .56) * w / cols;
        const y = (row + .22 + Math.random() * .56) * h / rows;
        const distance = Math.hypot((x-originX)/w, (y-originY)/h);
        const kind = gifts[Math.floor(Math.random() * gifts.length)];
        const gift = makeGift(pieces, kind);
        const tilt = Math.random() * 56 - 28;
        const size = Math.min(2.6, pitch/45) * (.58 + Math.random()*.58);
        const pose = (dx, dy, scale) => `translate(${x+dx}px,${y+dy}px) rotate(${tilt}deg) scale(${scale*size})`;
        const still = pose(0, 0, 1);
        gift.style.transform = reduced.matches ? still : "scale(0)";
        if (!reduced.matches) {
          gift.animate([
            {transform: pose(originX-x, originY-y, .1), opacity: .9},
            {transform: still, opacity: 1, offset: .26},
            {transform: pose(tilt*.3, -12, 1), opacity: 1, offset: .72},
            {transform: pose(tilt*.6, 50, .6), opacity: 0}
          ], {duration: 2800, delay: distance*110 + Math.random()*130, fill: "forwards", easing: "ease-out"});
        }
      }
    }
    clearTimeout(showerTimer);
    shower.replaceChildren(pieces);
    [784, 988, 1175, 1568, 1976].forEach((pitch, i) => bell(pitch, i * .09));
    showerTimer = setTimeout(() => shower.replaceChildren(), reduced.matches ? 1650 : 3600);
  }

  // A continuous low rush with irregular bursts of dry, bright crackle.
  // Mix it once so rapid taps only change the volume of a single source.
  let fireBuffer, fire;
  function fireSound(heat) {
    const ctx = soundContext();
    if (!ctx) return;
    if (!fireBuffer) {
      const rate = ctx.sampleRate;
      fireBuffer = ctx.createBuffer(1, rate * 4, rate);
      const samples = fireBuffer.getChannelData(0);
      let rumble = 0, hiss = 0, spark = 0, decay = 0;
      for (let i = 0; i < samples.length; i++) {
        const noise = Math.random() * 2 - 1;
        rumble += (noise - rumble) * .023;
        hiss += (noise - hiss) * .21;
        if (Math.random() < 32 / rate) {
          spark = .08 + .74 * Math.random() ** 3;
          decay = Math.exp(-1 / (rate * (.001 + Math.random() * .009)));
        }
        const swell = .8 + .12 * Math.sin(i * 14 / rate) + .08 * Math.sin(i * 33 / rate);
        samples[i] = (rumble * 3.2 + hiss * .24) * swell + noise * spark;
        spark *= decay;
      }
    }
    if (!fire) {
      const source = ctx.createBufferSource(), level = ctx.createGain();
      source.buffer = fireBuffer;
      source.loop = true;
      level.gain.value = 0;
      source.connect(level).connect(output);
      source.start();
      fire = {source, level};
    }
    fire.level.gain.setTargetAtTime(.045 + heat * .19, ctx.currentTime, .19);
  }

  // Keep a low-resolution field of heat only during the effect. Each
  // frame lifts the previous one through overlapping eddies. Fresh heat
  // travels from the mouth before a surface starts to burn on its own.
  function flameField() {
    const canvas = document.createElement("canvas");
    const ctx = canvas.getContext("2d");
    const ratio = Math.min(.85, Math.sqrt(240000 / (innerWidth * innerHeight)));
    const w = canvas.width = Math.ceil(innerWidth * ratio);
    const h = canvas.height = Math.ceil(innerHeight * ratio);
    const image = ctx.createImageData(w, h);
    const temperature = new Float32Array(w*h);
    const currents = new Float32Array(w*h);
    const sources = [];
    const sparks = [];
    let frame, last = 0;
    inferno.append(canvas);

    // Cache the turbulence. Offset it upward through the screen over time.
    for (const step of [3, 9, 24]) {
      const stride = Math.ceil(w/step)+1;
      const noise = Float32Array.from({length: stride*(Math.ceil(h/step)+1)}, () => Math.random()-.5);
      for (let y = 0; y < h; y++) {
        const v = (y%step)/step;
        for (let x = 0; x < w; x++) {
          const u = (x%step)/step;
          const n = Math.floor(y/step)*stride + Math.floor(x/step);
          const a = noise[n]*(1-u) + noise[n+1]*u;
          const b = noise[n+stride]*(1-u) + noise[n+stride+1]*u;
          currents[y*w+x] += (a*(1-v)+b*v)*Math.sqrt(step)*.64;
        }
      }
    }

    function kindle(x,y,radius,power) {
      const r2 = radius * radius;
      const endX = Math.min(w,x+radius), endY = Math.min(h,y+radius);
      for (let j = Math.max(0, Math.floor(y-radius)); j < endY; j++) {
        for (let i = Math.max(0, Math.floor(x-radius)); i < endX; i++) {
          const falloff = 1 - ((j-y)**2 + (i-x)**2)/r2;
          if (falloff > 0) temperature[j*w+i] = Math.max(temperature[j*w+i], power*falloff);
        }
      }
    }

    function draw(now) {
      frame = requestAnimationFrame(draw);
      if (now-last < 22) return;
      last = now;
      const drift = Math.floor(now*.08);
      const pixels = image.data;
      const current = sources.at(-1);
      for (let y = 0; y < h; y++) {
        const row = ((y+drift)%h)*w;
        const row2 = ((y+drift*2+97)%h)*w;
        const aboveMouth = current && now-current.time < 1150 && y < current.my;
        for (let x = 0; x < w; x++) {
          const i = y*w+x;
          const dx = currents[row+x], dy = currents[row2+x];
          const from = i + Math.max(1,Math.round(3.3 + dy*1.8))*w + Math.round(dx*1.9);
          let t = 0;
          if (from < temperature.length - 1 && x > 2 && x < w-3) {
            t = (temperature[from]*.72 + (temperature[from-1]+temperature[from+1])*.14)*.957 - .013;
          }
          // Keep rising heat behind the face, leaving the mouth visible.
          if (aboveMouth && Math.abs(x-current.mx) < current.radius) {
            t *= Math.max(0,1-(current.my-y)/current.radius);
          }
          temperature[i] = Math.max(0,t);
          const p = i*4;
          if (t <= 0) { pixels[p+3] = 0; continue; }
          pixels[p] = 155 + t*530;
          pixels[p+1] = t*255 - 18;
          pixels[p+2] = t*283 - 166;
          pixels[p+3] = t*600;
        }
      }
      for (let i = sources.length-1; i >= 0; i--) {
        const s = sources[i], age = now-s.time;
        if (age > 3100) { sources.splice(i,1); continue; }
        const vx = s.x-s.mx, vy = s.y-s.my;
        if (age < 870) {
          const length = Math.min(1,age/245);
          for (let j = 0; j < 72; j++) {
            const u = ((j+Math.random())/72)*length;
            const r = 4+u*17;
            const curl = Math.sin(14*u-now*.014)*u*12;
            const x = s.mx+vx*u+curl+(Math.random()-.5)*r;
            const y = s.my+vy*u+curl*.6+(Math.random()-.5)*r;
            kindle(x,y,r*(.32+.48*Math.random()),(1.24-.38*u)*Math.min(1,(870-age)/169));
          }
        }
        if (age < 245) continue;
        if (!s.lit) {
          s.lit = true;
          s.ignite();
        }
        const power = Math.min(1,(3100-age)/1000);
        for (let j = 0; j < 28; j++) {
          const x = s.x+(Math.random()-.5)*Math.min(w*.21,105);
          kindle(x,s.y+Math.random()*7,3+Math.random()*11,power*(.6+Math.random()*.8));
          if (Math.random() < .035) sparks.push({x, y:s.y, dx:Math.random()*3-1.5, life:Math.random()*33});
        }
      }
      ctx.putImageData(image,0,0);
      for (let i = sparks.length-1; i >= 0; i--) {
        const spark = sparks[i];
        if (--spark.life < 0) { sparks.splice(i,1); continue; }
        spark.x += spark.dx;
        spark.y -= 1+Math.random()*3;
        ctx.fillStyle = spark.life > 16 ? "#ffdb77" : "#ff7129";
        ctx.fillRect(spark.x,spark.y,1,2);
      }
    }
    frame = requestAnimationFrame(draw);
    return {
      emit(mx,my,x,y,radius,ignite) {
        sources.push({mx:mx*ratio, my:my*ratio, x:x*ratio, y:y*ratio, radius:radius*ratio, time:performance.now(), ignite});
      },
      stop() { cancelAnimationFrame(frame); canvas.remove(); }
    };
  }

  const sag = document.querySelector("#sag feDisplacementMap");
  const damageable = [...document.querySelectorAll("h1, .summary, .actions, .availability, .guide, .meter, .controls")];
  const damaged = new Set();
  let rescue, repairFrame;
  function scorch(x, y, hitX, hitY) {
    // Test the path of the plume against each item, including things
    // the disk breathes across on its way to the landing point.
    for (const part of damageable) {
      if (damaged.has(part)) continue;
      const box = part.getBoundingClientRect();
      for (let i = 2; i <= 12; i++) {
        const t = i/12, r = t*26;
        const px = x+(hitX-x)*t, py = y+(hitY-y)*t;
        if (px < box.left-r || px > box.right+r || py < box.top-r || py > box.bottom+r) continue;
        damaged.add(part);
        part.classList.add("scorched");
        break;
      }
    }
  }

  function restore() {
    cancelAnimationFrame(repairFrame);
    rescue?.remove();
    rescue = null;
    for (const part of damaged) part.classList.remove("scorched");
    damaged.clear();
    machine.classList.remove("melting", "healing");
    sag.setAttribute("scale", 105);
  }

  function repairPage() {
    if (!machine.classList.contains("melting") || reduced.matches) return restore();
    const bench = machine.parentNode;
    const base = bench.getBoundingClientRect();
    const angel = makeAngel("pile");
    angel.classList.add("rescuer");
    angel.insertAdjacentHTML("beforeend", `<svg class="wand" viewBox="0 0 64 74" stroke="#5d3d29" stroke-width="3" stroke-linejoin="round">
      <path d="M14 12L24 7 53 60Q54 69 44 67Z" fill="#a46b49"/>
      <path d="M26 31L35 26M31 39L40 34" stroke="#ffe289"/>
      <g transform="rotate(-27 21 20)">
        <rect x="1" y="10" width="43" height="23" rx="6" fill="#9c83d9"/>
        <path d="M8 12V31M37 12V31" stroke="#fff1b9"/>
        <path d="M22 5L27 15 38 16 30 24 32 34 22 29 12 34 14 24 6 16 17 15Z" fill="#ffd458"/>
      </g>
    </svg>`);
    bench.append(angel);
    rescue = angel;
    const size = angel.offsetWidth;
    const point = part => {
      const box = part.getBoundingClientRect();
      return {
        part, x:Math.min(base.width-size*.6, box.left-base.left+box.width*.5+size*.8),
        y:box.top-base.top+box.height*.5-size*.52
      };
    };
    const route = [...damaged].map(point).sort((a,b) => a.y-b.y);
    const top = machine.offsetTop, width = machine.offsetWidth, height = machine.offsetHeight;
    route.push({part: machine, x:width*.26, y:top+height*.24});
    if (soundContext()) {
      choir.currentTime = 0;
      choir.play().catch(() => {});
    }
    const start = performance.now();
    let index = 0, previous = 0;
    const stride = 640;
    function glide(now) {
      const elapsed = Math.max(0,now-start);
      const current = Math.min(route.length-1, Math.floor(elapsed/stride));
      const dest = route[current];
      const from = route[current-1] || {x:width*.88, y:dest.y-80};
      const t = Math.min(1, (elapsed-current*stride)/stride);
      const progress = t*t*(3-2*t);
      let x = from.x + (dest.x-from.x)*progress;
      let y = from.y + (dest.y-from.y)*progress - Math.sin(t*Math.PI)*40;
      let tilt = Math.sin(t*Math.PI)*9;
      while (index < current || (index === current && t >= .8)) {
        const part = route[index].part;
        angel.querySelector(".wand").animate([
          {transform:"rotate(50deg)"}, {transform:"rotate(-34deg)",offset:.38}, {transform:"rotate(0)"}
        ], 320);
        if (part === machine) machine.classList.add("healing");
        else part.classList.remove("scorched");
        note(345, 145, .095, .115, "triangle");
        bell(784 + index*92, .12);
        index++;
      }
      const u = Math.max(0, (elapsed-route.length*stride)/2200);
      if (u > 0) {
        const ease = Math.min(1,u)**2*(3-2*Math.min(1,u));
        x += width*.58*ease;
        y += height*.13*Math.sin(ease*Math.PI*3) - 180*Math.max(0,(u-1)*4)**2;
        tilt = Math.sin(ease*Math.PI*4)*8;
        if (u > previous+.015) {
          sag.setAttribute("scale",105*(1-ease));
          previous = u;
        }
      }
      const scale = Math.min(1,elapsed/340,Math.max(0,(1.25-u)*4));
      angel.style.transform = `translate(${x}px,${y}px) translate(-50%,-50%) rotate(${tilt}deg) scale(${scale})`;
      if (u >= 1.25) restore();
      else repairFrame = requestAnimationFrame(glide);
    }
    repairFrame = requestAnimationFrame(glide);
  }

  // Wind up a breath, then sweep the flame across the chassis. Keep the
  // button at home so the original tap target works throughout the effect.
  let breathDelay, breathTimer, windSource, flames;
  function breathe() {
    if (reduced.matches || diskButton.classList.contains("breathing")) return;
    // Take a breath while flying to each new position. Aim the jet at
    // real page elements, and ignite only the spot the flame reaches.
    const stops = [
      [machine, .45, .38, .52, .33],
      [document.querySelector("h1"), .4, .7, .8, .16],
      [document.querySelector(".primary"), .62, .68, .18, .18],
      [machine, .77, .65, .7, .45]
    ];
    flames = flameField();
    let index = 0, prior;
    function exhale() {
      const [target, u, v, tx, ty] = stops[index++ % stops.length];
      const home = diskButton.getBoundingClientRect();
      const box = target.getBoundingClientRect();
      const x = innerWidth * tx, y = Math.max(85, innerHeight * ty);
      const hitX = Math.max(65, Math.min(innerWidth-65, box.left + u * box.width));
      const hitY = Math.max(65, Math.min(innerHeight-45, box.top + v * box.height));
      const swell = Math.min(3.25, innerWidth * .25 / home.width);
      const unit = home.width * swell / 72;
      const dx = hitX-x, dy = hitY-y-6*unit;
      diskButton.style.setProperty("--aim", Math.atan2(-dx,dy) + "rad");
      const dest = {x: x-home.left-home.width/2, y: y-home.top-home.height/2, size: swell};
      const from = prior || {x: 0, y: 0, size: 1};
      bounce?.cancel();
      bounce = disk.animate(Array.from({length: 21}, (_, i) => {
        const t = i/20, progress = t*t*(3-2*t);
        const arc = Math.sin(t*Math.PI);
        const px = from.x+(dest.x-from.x)*progress;
        const py = from.y+(dest.y-from.y)*progress - arc*Math.min(65, y*.22);
        const size = from.size+(dest.size-from.size)*progress;
        return {transform: `translate(${px}px,${py}px) rotate(${arc*Math.sign(dest.x-from.x)*14}deg) scale(${size})`};
      }), {duration: 585, fill: "forwards"});
      prior = dest;
      diskButton.classList.add("breathing");
      breathDelay = setTimeout(() => {
        flames.emit(x, y+6*unit, hitX, hitY, 26*unit, () => {
          scorch(x, y+6*unit, hitX, hitY);
          fireSound(heatStep/maxHeat);
          whoosh();
          if (target === machine) machine.classList.add("melting");
        });
      }, 585);
    }
    function whoosh() {
      const ctx = soundContext();
      if (!ctx) return;
      const source = ctx.createBufferSource(), wind = ctx.createBiquadFilter(), level = ctx.createGain();
      source.buffer = noiseBuffer(ctx);
      source.loop = true;
      const now = ctx.currentTime;
      if (index === 1) {
        // A single soft, rounded squeak underneath the exhale.
        const voice = ctx.createOscillator(), volume = ctx.createGain();
        voice.frequency.setValueCurveAtTime(new Float32Array([255,360,475,451,422,315,248]), now, .4);
        volume.gain.setValueCurveAtTime(new Float32Array([0,.029,.038,.025,.012,0]), now, .4);
        voice.connect(volume).connect(output);
        voice.start(now);
        voice.stop(now+.41);
      }
      wind.type = "bandpass";
      wind.frequency.setValueAtTime(430, now);
      wind.frequency.exponentialRampToValueAtTime(2350, now + .32);
      wind.frequency.exponentialRampToValueAtTime(320, now + .7);
      level.gain.setValueCurveAtTime(new Float32Array([0,.07,.16,.12,.14,.11,.08,0]), now, .97);
      source.connect(wind).connect(level).connect(output);
      source.start(now);
      source.stop(now + 1.01);
      windSource = source;
    }
    exhale();
    breathTimer = setInterval(exhale, 1700);
  }

  const maxHeat = 9, heatInterval = 570;
  let heatStep = 0, heatTimer;
  function stoke() {
    heatStep++;
    const heat = heatStep / maxHeat;
    diskButton.dataset.pressure = 1 + Math.ceil(4 * heat);
    inferno.classList.add("burning");
    if (fire) fireSound(heat);
    if (heatStep >= 4) breathe();
    if (heatStep === maxHeat && !reduced.matches) {
      inferno.classList.add("peak");
      if (machine.classList.contains("melting")) {
        note(155, 38, 0, 1.25, "triangle");
        note(85, 43, .07, 1.55);
      }
    }
    // Even a flurry of taps takes a few seconds to reach full blaze.
    heatTimer = setTimeout(() => {
      heatTimer = null;
      if (heatStep < taps - 1) stoke();
    }, heatInterval);
  }

  function resetPressure(heal = false) {
    clearTimeout(cooldown);
    taps = 0;
    delete diskButton.dataset.pressure;
    diskButton.classList.remove("inflating");
    clearTimeout(heatTimer);
    clearTimeout(breathDelay);
    flames?.stop();
    flames = null;
    clearInterval(breathTimer);
    windSource?.stop();
    windSource = null;
    diskButton.classList.remove("breathing");
    if (heal) repairPage();
    else restore();
    heatTimer = null;
    heatStep = 0;
    inferno.classList.remove("burning", "peak");
    if (fire) {
      fire.level.gain.setTargetAtTime(0, context.currentTime, .22);
      fire.source.stop(context.currentTime + 1.1);
      fire = null;
    }
  }

  function cancelGesture() {
    if (rescue) choir.pause();
    resetPressure();
    clearTimeout(releaseTimer);
    clearTimeout(showerTimer);
    stopAir?.();
    flight?.cancel();
    shower.replaceChildren();
    stopAir = flight = null;
  }

  function launch() {
    const start = getComputedStyle(disk).transform;
    resetPressure();
    if (reduced.matches) {
      react("love", 800);
      showerGifts(innerWidth/2, innerHeight/2);
      return;
    }
    react("love", 0);
    diskButton.dataset.pressure = 5;
    stopAir = balloonSound();
    const home = diskButton.getBoundingClientRect();
    const x = home.left + home.width / 2, y = home.top + home.height / 2;
    const w = innerWidth, h = innerHeight;
    const frame = (offset, cx, cy, tilt, size) => ({
      offset, transform: `translate(${cx-x}px,${cy-y}px) rotate(${tilt}deg) scale(${size})`
    });
    const duration = 2180, releaseTime = .62;
    const right = w - Math.max(72, w*.13), top = Math.max(76, h*.15);
    flight = disk.animate([
      {offset: 0, transform: start},
      frame(.19, x - Math.min(100, w*.08), Math.min(y, h*.32), -20, 1.8),
      frame(.38, w*.55, top+28, 16, 1.6),
      frame(.55, right, top, 6, 1.85),
      frame(releaseTime, right, top, 0, 2.25),
      frame(.65, right, top, 0, 0),
      frame(.8, x, y, 0, 0),
      frame(.92, x, y, 0, 1.19),
      frame(1, x, y, 0, 1)
    ].map(key => ({ ...key, easing: "ease-in-out" })), duration);
    releaseTimer = setTimeout(() => {
      stopAir?.();
      stopAir = null;
      delete diskButton.dataset.pressure;
      note(450, 90, 0, .15);
      showerGifts(right, top);
    }, duration * releaseTime);
    flight.onfinish = () => {
      flight = null;
      react("cheer", 800);
    };
  }

  function pump(clean) {
    clearTimeout(cooldown);
    taps = Math.min(taps + 1, clean ? 5 : maxHeat + 1);
    const pendingHeat = clean ? 0 : taps - 1 - heatStep;
    cooldown = setTimeout(() => {
      const lastPose = flames && getComputedStyle(disk).transform;
      if (taps > 1) react(health.dataset.mood, 0);
      resetPressure(!clean);
      if (lastPose) bounce = disk.animate([{transform:lastPose},{transform:"none"}], {duration:560,easing:"ease-in-out"});
    }, clean ? 1150 : pendingHeat * heatInterval + (taps > maxHeat ? 3450 : 1850));
    if (taps === 1) return;
    if (!clean) {
      if (taps === 2) react("angry", 0);
      if (!heatTimer && heatStep < maxHeat) stoke();
      return;
    }
    diskButton.dataset.pressure = taps;
    react("love", 0);
    diskButton.classList.add("inflating");
    note(110 * taps, 155 * taps, 0, .19, "triangle");
    if (taps === 5) {
      clearTimeout(cooldown);
      cooldown = setTimeout(launch, 185);
    }
  }

  function interrupt() {
    if (taps || flight || shower.childElementCount || rescue) {
      cancelGesture();
      react(health.dataset.mood, 0);
    }
  }
  window.addEventListener("keydown", e => { if (e.key === "Escape") interrupt(); });
  window.addEventListener("blur", interrupt);
  document.addEventListener("visibilitychange", interrupt);

  diskButton.onpointerenter = e => {
    if (flight || taps || diskButton.classList.contains("thankful")) return;
    if (e.pointerType === "mouse" && meter.getAttribute("aria-valuenow") !== "0") react("wink", 480);
  };
  diskButton.onkeydown = e => {
    if (e.repeat && e.key === "Enter") e.preventDefault();
  };
  diskButton.onclick = () => {
    if (rescue) { choir.pause(); restore(); }
    if (flight || (taps === 5 && diskButton.classList.contains("inflating"))) return;
    const count = Number(meter.getAttribute("aria-valuenow"));
    if (!count) {
      pump(false);
      if (taps === 1) {
        react("angry", 1200);
        note(165, 78, 0, .24, "triangle");
        note(127, 57, .125, .32, "triangle");
      }
      return;
    }
    if (count === laptop.length) {
      pump(true);
      if (taps === 1) thankYou();
      return;
    }
    react("love", 1200);
    bell(784);
    bell(1047, .1);
  };

  function updateDisk(remaining, score, spot) {
    interrupt();
    const count = laptop.length - remaining;
    const mood = count < 3 ? "sad" : count < 7 ? "neutral" : "happy";
    const previous = Number(meter.getAttribute("aria-valuenow"));
    health.dataset.mood = mood;
    meter.setAttribute("aria-valuenow", count);
    meter.setAttribute("aria-valuetext", `${count} of ${laptop.length} spots clean. Disk is ${mood}.`);
    Array.from(meter.children).forEach((cell, i) => cell.classList.toggle("lit", i < count));
    readout.textContent = (remaining ? "" : "Sparkling clean! ") + score / 10 + " GB cleaned so far";
    health.title = readout.textContent;
    const hint = !remaining ? "Tap repeatedly to fill with love" : !count ? "Tap repeatedly to heat up" : "Tap the disk";
    diskButton.title = readout.textContent + " · " + hint;
    diskButton.setAttribute("aria-label", "Cheer up the disk. " + hint);
    if (count < previous && score) react("alarm", 850);
    else if (!spot) react(mood, 0);
    else if (!remaining) react("cheer", 1800);
    else if (spot.fan !== undefined) react("breeze");
    else if (!spot.shape) react("gasp", 290);
    else react("wink", 420);
  }

  // Soft white strokes accumulate on a page-sized layer behind the content.
  // Half resolution is enough for the feathered edge, even on Retina displays.
  const wash = document.querySelector(".wash");
  const paint = wash.getContext("2d");
  let lastDab;
  function sizeWash() {
    const width = Math.ceil(wash.clientWidth / 2);
    const height = Math.ceil(wash.clientHeight / 2);
    if (!paint || !width || !height || (wash.width === width && wash.height === height)) return;
    const saved = document.createElement("canvas");
    saved.width = wash.width;
    saved.height = wash.height;
    saved.getContext("2d").drawImage(wash, 0, 0);
    wash.width = width;
    wash.height = height;
    paint.drawImage(saved, 0, 0, width, height);
    lastDab = null;
  }
  sizeWash();
  new ResizeObserver(sizeWash).observe(wash);

  // Space dabs by distance so a stationary brush only makes bubbles.
  function whiten(x, y) {
    if (!paint) return;
    const radius = innerWidth < 600 ? 21 : 30;
    x = (x + scrollX) / 2;
    y = (y + scrollY) / 2;
    if (!lastDab) {
      lastDab = { x, y };
      return;
    }
    const dx = x - lastDab.x, dy = y - lastDab.y;
    const distance = Math.hypot(dx, dy);
    const step = radius * .36;
    for (let d = step; d <= distance; d += step) {
      lastDab.x += dx * step / distance;
      lastDab.y += dy * step / distance;
      const { x: cx, y: cy } = lastDab;
      if (distance > step * 2 && surfaceAt(cx * 2 - scrollX, cy * 2 - scrollY).tool !== soap) continue;
      const fade = paint.createRadialGradient(cx, cy, 0, cx, cy, radius);
      // Accumulate alpha only. Repeated translucent white gradients can
      // introduce gray specks from rounding in premultiplied RGB.
      fade.addColorStop(0, "rgba(0,0,0,.07)");
      fade.addColorStop(.42, "rgba(0,0,0,.055)");
      fade.addColorStop(.76, "rgba(0,0,0,.016)");
      fade.addColorStop(1, "transparent");
      paint.fillStyle = fade;
      paint.fillRect(cx - radius, cy - radius, radius * 2, radius * 2);
    }
  }

  // Use the actual surface under the tip, including during touch capture.
  const soap = document.querySelector(".touch-soap");
  const nozzle = document.querySelector(".touch-vacuum");
  const zones = new Map();
  let heldPointer = null, scrubTimer, tipX, tipY, tool, activeZone;
  let pressTime, lastSoapTip, exitAnimation;
  // A native cursor changes instantly. Animate a non-interactive copy at its
  // last position outside the text, with the bristles as the pivot.
  function leaveSoap() {
    if (!lastSoapTip) return;
    const { x, y, mouse } = lastSoapTip;
    lastSoapTip = null;
    if (reduced.matches) return;
    const ghost = document.createElement("img");
    ghost.src = soap.src;
    ghost.alt = "";
    ghost.className = "retiring-soap";
    ghost.style.width = mouse ? "108px" : "70px";
    ghost.style.left = x - (mouse ? 24 : 15) + "px";
    ghost.style.top = y - (mouse ? 76 : 49) + "px";
    document.body.append(ghost);
    exitAnimation = ghost.animate([
      { transform: "scale(1)", opacity: 1 },
      { transform: "scale(.8) rotate(-8deg)", opacity: .8, offset: .32 },
      { transform: "scale(.05) rotate(16deg)", opacity: 0 }
    ], {duration: 175, easing: "ease-out"});
    exitAnimation.onfinish = exitAnimation.oncancel = () => ghost.remove();
  }
  function soapTip(e, nextTool) {
    if (nextTool === soap) {
      if (!lastSoapTip) exitAnimation?.cancel();
      lastSoapTip = { x: e.clientX, y: e.clientY, mouse: e.pointerType === "mouse" };
    } else if (!nextTool) leaveSoap();
    else lastSoapTip = null;
  }
  function surfaceAt(x, y) {
    const target = document.elementFromPoint(x, y);
    const zone = target?.closest(".cleanup-zone");
    if (zone) return { zone, tool: zone === machine ? nozzle : soap };
    const text = !target || target.closest(".intro-copy, .actions, .hero-copy, .story, .product, footer > span, button, a");
    return { zone: null, tool: text ? null : soap };
  }
  function clearTool() {
    clearTimeout(scrubTimer);
    lastDab = null;
    motor?.();
    for (const stroke of strokes) stroke.stop();
    nextStroke = 0;
    document.querySelectorAll(".bubble").forEach(bubble => bubble.remove());
    soap.hidden = nozzle.hidden = true;
    tool = null;
  }
  function trackBrush(e, initial = false) {
    tipX = e.clientX;
    tipY = e.clientY;
    const surface = surfaceAt(tipX, tipY);
    soapTip(e, surface.tool);
    if (activeZone !== surface.zone) {
      zones.get(activeZone)?.endStroke();
      activeZone = surface.zone;
    }
    if (surface.tool !== tool) {
      clearTool();
      tool = surface.tool;
      if (tool === nozzle) vacuum();
      else if (tool === soap) {
        if (initial && !activeZone) scrubTimer = setTimeout(scrub, 160);
        else scrub();
      }
    }
    if (!tool) return;
    if (tool === soap) whiten(tipX, tipY);
    if (e.pointerType !== "mouse") {
      tool.hidden = false;
      const offset = tool === nozzle ? "translate(-13%,-83%)" : "translate(-22%,-70%)";
      tool.style.transform = `translate3d(${tipX}px,${tipY}px,0) ${offset}`;
    }
    zones.get(activeZone)?.sweep(e);
  }
  function scrub() {
    brush();
    const bubble = document.createElement("span");
    bubble.className = "bubble";
    bubble.setAttribute("aria-hidden", "true");
    bubble.style.left = tipX - 8 + (Math.random() - .5) * 18 + "px";
    bubble.style.top = tipY - 8 + (Math.random() - .5) * 10 + "px";
    document.body.append(bubble);
    const drift = (Math.random() - .5) * 46;
    const size = .5 + Math.random() * .75;
    const frames = reduced.matches ? [{ opacity: .8 }, { opacity: 0 }] : [
      { transform: "scale(.25)", opacity: .75 },
      { transform: `translate(${drift*.35}px,-13px) scale(${size})`, opacity: 1, offset: .35 },
      { transform: `translate(${drift}px,-46px) scale(.35)`, opacity: 0 }
    ];
    bubble.animate(frames, reduced.matches ? 250 : 530).onfinish = () => bubble.remove();
    scrubTimer = setTimeout(scrub, 68);
  }
  function stopScrubbing() {
    if (heldPointer === null) return;
    if (!soap.hidden) leaveSoap();
    zones.get(activeZone)?.endStroke();
    activeZone = null;
    heldPointer = null;
    document.documentElement.classList.remove("scrubbing");
    clearTool();
  }
  window.addEventListener("pointerdown", e => {
    if (!e.isPrimary || e.button !== 0) return;
    stopScrubbing();
    const surface = surfaceAt(e.clientX, e.clientY);
    if (!surface.tool) return;
    if (e.pointerType === "mouse") e.preventDefault();
    document.documentElement.classList.add("scrubbing");
    heldPointer = e.pointerId;
    pressTime = e.timeStamp;
    if (surface.zone) clickSound();
    trackBrush(e, true);
  }, { capture: true });
  window.addEventListener("pointermove", e => {
    if (heldPointer === null && e.pointerType === "mouse" && !e.buttons) {
      soapTip(e, surfaceAt(e.clientX, e.clientY).tool);
      return;
    }
    if (e.pointerId !== heldPointer) return;
    if (!(e.buttons & 1)) return stopScrubbing();
    trackBrush(e);
  }, { capture: true, passive: true });
  // Ordinary swipes still scroll. After a deliberate hold, keep the stroke
  // active across text and the laptop until the finger lifts.
  window.addEventListener("touchmove", e => {
    if (heldPointer !== null && e.touches.length === 1 && e.cancelable && e.timeStamp - pressTime >= 160) {
      e.preventDefault();
    }
  }, { passive: false });
  for (const name of ["pointerup", "pointercancel"]) {
    window.addEventListener(name, e => {
      if (e.pointerId === heldPointer) stopScrubbing();
    }, true);
  }
  window.addEventListener("blur", stopScrubbing);
  window.addEventListener("scroll", stopScrubbing, { passive: true });
  document.addEventListener("visibilitychange", stopScrubbing);
  document.addEventListener("dragstart", stopScrubbing);
  document.documentElement.addEventListener("pointerleave", stopScrubbing);

  function setupZone(zone, spots) {
    const mess = zone.querySelector(".mess");
    const fans = zone.querySelectorAll(".fan");
    const isFooter = zone.classList.contains("scatter");
    const targets = [];
    if (isFooter) {
      for (let i = 0; i < 2; i++) {
        const lane = document.createElement("div");
        lane.className = "side-lane";
        zone.prepend(lane);
      }
    }
    let previous, bounds, refillTimer, score = 0;

    function update(spot) {
      const remaining = targets.filter(t => !t.parked && !t.button.disabled);
      zone.classList.toggle("won", !remaining.length);
      if (!isFooter) updateDisk(remaining.length, score, spot);
      return remaining.length;
    }

    function reset() {
      stop();
      clearTimeout(refillTimer);
      score = 0;
      if (isFooter) choir.pause();
      fans.forEach(fan => fan.classList.remove("running"));
      mess.replaceChildren();
      targets.length = 0;
      spots.forEach(addTarget);
      if (isFooter) packFooter(zone, targets, addTarget);
      update();
    }

    function addTarget(spot, i) {
      const button = document.createElement("button");
      button.className = spot.shape ? "target" : "target splat";
      button.style.cssText = `--tilt:${i % 3 === 0 ? 6 : -8}deg;--lag:-${i * .77}s`;
      if (!isFooter) {
        button.style.left = spot.x + "%";
        button.style.top = spot.y + "%";
        button.style.width = spot.width + "%";
      }
      button.setAttribute("aria-label", isFooter ? `Wash ${spot.mood} Poo ${i+1}` : `Clean ${spot.name}, ${spot.size/10} GB`);
      const art = spot.shape ? `<use href="#${spot.shape}"/><g fill="#281622">${faces[spot.mood]}</g>` :
        `<use href="#splash" transform="rotate(${i*43} 50 50)"/>`;
      button.innerHTML = `<svg viewBox="0 0 100 100" aria-hidden="true">${art}</svg>`;
      button.onclick = () => {
        if (button.disabled) return;
        collect(button, spot);
        const next = mess.querySelector("button:enabled:not([hidden])");
        (next || (isFooter ? zone : replay)).focus({ preventScroll: true });
      };
      targets.push({button, spot});
      mess.append(button);
    }

    function refill() {
      if (document.hidden || (!isFooter && (taps > 1 || flight || shower.childElementCount))) {
        refillTimer = setTimeout(refill, 2000);
        return;
      }
      const empty = targets.filter(t => !t.parked && t.button.disabled);
      if (!empty.length) return;
      const characters = empty.filter(t => t.spot.shape);
      const choices = characters.length ? characters : empty;
      const {button, spot} = choices[Math.floor(Math.random() * choices.length)];
      button.getAnimations().forEach(animation => animation.cancel());
      button.disabled = button.hidden = false;
      bounds = null;
      if (spot.fan !== undefined) fans[spot.fan].classList.remove("running");
      update();
      if (!isFooter && !reduced.matches) {
        button.animate([.2, 1.16, 1].map(scale => ({
          transform: `translate(-50%,-50%) scale(${scale})`
        })), { duration: 340, easing: "ease-out" });
      }
      const box = zone.getBoundingClientRect();
      if (box.bottom > 0 && box.top < innerHeight) {
        const pitch = 130 + Math.random() * 50;
        note(pitch, 48, 0, .24, "triangle");
        note(pitch + 16, 53, .008, .21, "triangle");
        note(260, 74, .145, .1);
      }
      if (empty.length > 1) refillTimer = setTimeout(refill, 2400 + Math.random() * 1500);
    }

    function collect(button, spot, dx = 0, dy = 0) {
      button.disabled = true;
      score += spot.size || 0;
      if (spot.fan !== undefined) fans[spot.fan].classList.add("running");
      const left = update(spot);
      if (isFooter) {
        brush();
        if (choir.paused && audio.getAttribute("aria-pressed") === "true") {
          choir.currentTime = 0;
          choir.play().catch(() => {});
        }
        releaseAngel(button, spot, bounds?.width ?? zone.clientWidth);
      } else {
        const pitch = 30 * (spots.length - left);
        note(160 + pitch * .6, 470 + pitch);
        note(675 + pitch, 390, .065, .1);
      }

      if (!isFooter && !reduced.matches) {
        button.animate([
          { transform: "translate(-50%,-50%) scale(1.08)" },
          { transform: `translate(-50%,-50%) translate(${dx}px,${dy}px) rotate(92deg) scale(0)` }
        ], { duration: 210, easing: "ease-in", fill: "forwards" });
        const pop = document.createElement("span");
        pop.className = "pop";
        pop.textContent = "+" + spot.size / 10 + " GB ✦";
        pop.style.left = Math.min(90, Math.max(10, spot.x)) + "%";
        pop.style.top = button.style.top;
        mess.append(pop);
        pop.animate([
          { transform: "translate(-50%,0) scale(.5)", opacity: 0 },
          { transform: "translate(-50%,-80%)", opacity: 1, offset: .26 },
          { transform: "translate(-50%,-210%)", opacity: 0 }
        ], 740).onfinish = () => pop.remove();
      } else if (!isFooter) button.hidden = true;

      if (!left) {
        stop();
        clearTimeout(refillTimer);
        refillTimer = setTimeout(refill, 8000);
        if (!isFooter) [523, 659, 784, 1047].forEach((hz, i) => note(hz, hz, .12 + i * .09, .46));
      }
    }

    // The laptop scatters stars behind the vacuum.
    const trail = isFooter ? [] : Array.from({ length: 10 }, () => {
      const star = document.createElement("span");
      star.className = "spark";
      star.textContent = "✦";
      star.setAttribute("aria-hidden", "true");
      zone.append(star);
      return star;
    });
    let starIndex = 0, lastSpark = 0;
    // Measure once per stroke so CSS can move targets at breakpoints.
    function measure() {
      bounds = zone.getBoundingClientRect();
      for (const target of targets) {
        target.x = target.button.offsetLeft;
        target.y = target.button.offsetTop;
        target.radius = Math.max(isFooter ? 12 : 22, target.button.offsetWidth / 2);
      }
    }
    function sweep(e) {
      if (zone.classList.contains("won")) return;
      if (!bounds) measure();
      const box = bounds;
      const x = e.clientX - box.left, y = e.clientY - box.top;
      if (!isFooter && !reduced.matches && previous && x >= 0 && x <= box.width &&
          y >= 0 && y <= box.height && e.timeStamp - lastSpark > 45) {
        lastSpark = e.timeStamp;
        const position = `translate3d(${x}px,${y}px,0)`;
        trail[starIndex].animate([
          { transform: position + " translate(-50%, -50%)", opacity: 1 },
          { transform: position + " translate(-50%, -145%) rotate(80deg) scale(0)", opacity: 0 }
        ], 390);
        starIndex = (starIndex + 1) % trail.length;
      }
      // Test the entire stroke, including fast swipes between pointer events.
      const vx = previous ? previous.x - x : 0, vy = previous ? previous.y - y : 0;
      previous = {x, y};
      targets.forEach(({button, spot, x: cx, y: cy, radius, parked}) => {
        if (button.disabled || parked) return;
        const dx = cx - x, dy = cy - y;
        const k = Math.max(0, Math.min(1, (dx * vx + dy * vy) / (vx * vx + vy * vy || 1)));
        if (Math.hypot(dx - vx * k, dy - vy * k) <= radius) {
          collect(button, spot, vx * k - dx, vy * k - dy);
        }
      });
    }
    function stop() {
      previous = null;
    }
    zones.set(zone, { sweep, endStroke: stop });
    if (!isFooter) {
      zone.onpointerleave = () => gaze.style.removeProperty("transform");
    }
    zone.onpointermove = e => {
      if (!isFooter && !reduced.matches) {
        // Share the sweep bounds. No layout reads on each pointer move.
        if (!bounds) measure();
        const x = Math.max(-1, Math.min(1, (e.clientX - bounds.left) / bounds.width * 2 - 1));
        const y = Math.max(0, Math.min(1, (e.clientY - bounds.top) / bounds.height));
        gaze.style.transform = `translate(${4*x}px, ${2*y}px)`;
      }
    };
    function invalidateBounds() {
      bounds = previous = null;
    }
    if (isFooter) {
      new ResizeObserver(() => {
        packFooter(zone, targets, addTarget);
        update();
        invalidateBounds();
      }).observe(document.body);
    }
    window.addEventListener("resize", invalidateBounds);
    window.addEventListener("scroll", invalidateBounds, { passive: true });
    window.addEventListener("blur", stop);
    reset();
    return reset;
  }

  const resetLaptop = setupZone(machine, laptop);
  const resetFooter = setupZone(document.querySelector(".scatter"), scatter);
  replay.onclick = () => {
    stopSong();
    resetLaptop();
    resetFooter();
    paint?.clearRect(0, 0, wash.width, wash.height);
    lastDab = null;
  };
})();
