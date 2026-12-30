// Map view: draws one map (vector drawing or satellite tiles), floors, markers, the player arrow,
// and handles pan / zoom / heading-up rotation.
(function () {
  'use strict';
  const Geo = window.MMGeo;
  const SVGNS = 'http://www.w3.org/2000/svg';
  const PPM_MAX = 16;          // closest zoom: pixels per metre
  const FOLLOW_SPAN_M = 240;   // default zoom shows about this many metres across
  const PLACE_SPAN_M = 120;    // "zoomed in": the window shows less than this many metres across
  const FONT = '"Segoe UI Variable Text", "Segoe UI", "Microsoft YaHei UI", sans-serif';
  const LABEL_FONT = '600 10px ' + FONT;
  // From the centre of a full-size marker down to its name, as in style.css.
  const LABEL_GAP = { quest: 9, extract: 5, transit: 5, boss: 6, pack: 9, start: 7 };

  function el(tag, cls, text) {
    const e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text != null) e.textContent = text;
    return e;
  }
  function svgEl(tag, cls) {
    const e = document.createElementNS(SVGNS, tag);
    if (cls) e.setAttribute('class', cls);
    return e;
  }
  const clamp = (v, a, b) => Math.min(b, Math.max(a, v));

  // Remove anything active from a downloaded SVG before it goes into the page.
  function sanitizeSvg(root) {
    const bad = root.querySelectorAll('script, foreignObject, iframe, object, embed, audio, video, animate, set');
    bad.forEach((n) => n.remove());
    const all = root.querySelectorAll('*');
    for (const n of [root, ...all]) {
      for (const a of Array.from(n.attributes)) {
        const name = a.name.toLowerCase();
        if (name.startsWith('on')) n.removeAttribute(a.name);
        else if ((name === 'href' || name === 'xlink:href') && !a.value.trim().startsWith('#')) n.removeAttribute(a.name);
      }
    }
  }

  // ---- satellite tiles ----
  class TileLayer {
    constructor(parent) {
      this.el = el('div', 'mm-tiles');
      parent.appendChild(this.el);
      this.tiles = new Map();
      this.url = null;
      this.cfg = null;
    }

    set(url, cfg) {
      if (url === this.url) return;
      this.url = url;
      this.cfg = cfg;
      this.cap = Infinity;   // finest zoom level that can be had right now (lower while offline)
      this.capAt = 0;
      this.el.textContent = '';
      this.tiles.clear();
    }

    // vis: visible rectangle in map units; s: px per map unit
    update(vis, s) {
      if (!this.url) return;
      const T = this.cfg.tileSize;
      if (this.cap !== Infinity && Date.now() - this.capAt > 120000) this.cap = Infinity; // try the finer tiles again
      const z = clamp(Math.ceil(Math.log2(Math.max(s * (window.devicePixelRatio || 1), 0.01)) - 0.35), this.cfg.minZoom, Math.max(this.cfg.minZoom, Math.min(this.cfg.maxZoom, this.cap)));
      this.lastS = s; this.lastVis = vis;
      const span = T / Math.pow(2, z); // map units per tile
      const b = this.cfg.rect;
      const u0 = Math.max(vis.u0, b.u0), u1 = Math.min(vis.u1, b.u1);
      const v0 = Math.max(vis.v0, b.v0), v1 = Math.min(vis.v1, b.v1);
      const need = new Set();
      if (u1 > u0 && v1 > v0) {
        const x0 = Math.floor(u0 / span), x1 = Math.floor((u1 - 1e-9) / span);
        const y0 = Math.floor(v0 / span), y1 = Math.floor((v1 - 1e-9) / span);
        if ((x1 - x0 + 1) * (y1 - y0 + 1) <= 400) {
          for (let x = x0; x <= x1; x++) {
            for (let y = y0; y <= y1; y++) {
              const key = z + '/' + x + '/' + y;
              need.add(key);
              if (!this.tiles.has(key)) this.add(key, z, x, y);
            }
          }
        }
      }
      let pending = 0;
      for (const [key, t] of this.tiles) if (need.has(key) && !t.done) pending++;
      for (const [key, t] of this.tiles) {
        const size = (T / Math.pow(2, t.z)) * s;
        if (!need.has(key) && (pending === 0 || t.z === z)) { t.img.remove(); this.tiles.delete(key); continue; }
        t.img.style.left = t.x * size + 'px';
        t.img.style.top = t.y * size + 'px';
        t.img.style.width = size + 0.6 + 'px';
        t.img.style.height = size + 0.6 + 'px';
        t.img.style.zIndex = String(t.z);
      }
    }

    add(key, z, x, y) {
      const img = new Image();
      img.className = 'mm-tile';
      img.draggable = false;
      img.decoding = 'async';
      const t = { img, z, x, y, done: false };
      img.onload = () => {
        t.done = true;
        if (img.naturalWidth > 1) { img.classList.add('on'); return; }
        // a 1x1 answer means "not saved and no connection": use the coarser tiles that are
        img.style.visibility = 'hidden';
        if (z - 1 < this.cap) {
          this.cap = z - 1; this.capAt = Date.now();
          if (this.lastVis) setTimeout(() => this.update(this.lastVis, this.lastS), 0);
        }
      };
      img.onerror = () => { t.done = true; img.style.visibility = 'hidden'; };
      // tiles come through the app, which keeps a copy of each on disk
      img.src = this.url.replace('{z}', z).replace('{x}', x).replace('{y}', y).replace(/^https:\/\//, 'mmtile://');
      this.tiles.set(key, t);
      this.el.appendChild(img);
    }
  }

  class MapView {
    // hooks: onPick(item), onHover(item|null, event), onUserMove(), onZoom(ppm), onFloor(idx, auto), canWheel()
    constructor(root, hooks) {
      this.root = root;
      this.hooks = hooks || {};
      this.world = el('div', 'mm-world');
      this.imagery = el('div', 'mm-imagery');
      this.baseTiles = new TileLayer(this.imagery);
      this.svgHost = el('div', 'mm-svg');
      this.imagery.appendChild(this.svgHost);
      this.shadow = this.svgHost.attachShadow({ mode: 'open' });
      this.floorTiles = new TileLayer(this.imagery);
      this.floorTiles.el.classList.add('mm-floor-tiles');
      this.vec = svgEl('svg', 'mm-vec');
      this.wallPath = svgEl('path', 'mm-walls');
      this.zonesG = svgEl('g');
      this.trailLine = svgEl('polyline', 'mm-trail');
      this.targetLine = svgEl('line', 'mm-tline');
      this.routeEdge = svgEl('polyline', 'mm-route-edge'); // the quest route, dark underneath
      this.routeLine = svgEl('polyline', 'mm-route');
      this.estLine = svgEl('polyline', 'mm-est-line'); // the estimated path since the last true position
      this.estRing = svgEl('circle', 'mm-est-ring'); // how far off the estimate may be
      this.friendRings = svgEl('g');
      this.vec.append(this.wallPath, this.zonesG, this.friendRings, this.routeEdge, this.routeLine, this.trailLine, this.estLine, this.estRing, this.targetLine);
      this.markersEl = el('div', 'mm-markers');
      this.playerEl = el('div', 'mm-player');
      // two looks: a dot with the field of view fading out in front of it, or an arrow
      this.playerEl.innerHTML =
        '<svg viewBox="-12 -12 24 24" width="30" height="30">' +
        '<defs><radialGradient id="mm-fov-g" gradientUnits="userSpaceOnUse" cx="0" cy="0" r="58">' +
        '<stop offset="0" stop-color="#fff" stop-opacity=".62"/><stop offset=".55" stop-color="#fff" stop-opacity=".22"/><stop offset="1" stop-color="#fff" stop-opacity="0"/></radialGradient></defs>' +
        '<path class="mm-fov" d="M0 0 L-35.7 -45.7 A58 58 0 0 1 35.7 -45.7 Z" fill="url(#mm-fov-g)"/>' +
        '<path class="mm-cone" d="M0 0 L-9 -22 A24 24 0 0 1 9 -22 Z"/>' +
        '<path class="mm-arrow" d="M0 -9 L6.5 7 L0 3.6 L-6.5 7 Z"/>' +
        '<circle class="mm-dot" r="5.6"/></svg>';
      this.playerEl.classList.add('as-dot');
      this.friendsEl = el('div', 'mm-friends');   // the others in the group, each drawn like "me" in its own colour
      this.friends = [];
      this.world.append(this.imagery, this.vec, this.markersEl, this.friendsEl, this.playerEl);
      this.edgesEl = el('div', 'mm-edges');
      root.append(this.world, this.edgesEl);

      this.bundle = null; this.def = null; this.proj = null;
      this.cu = 0; this.cv = 0; this.s = 1; this.theta = 0;
      this.floor = -1; this.floorAuto = true;
      this.player = null; this.trail = []; this.live = [];
      this.items = [];
      this.target = null;
      this.opts = { follow: true, rotate: false, style: 'svg', show: {} };
      this.followPpm = null;   // zoom to use while following (null = default)
      this.fitted = true;      // showing all the map (or the route preview's points)
      this.svgGroups = [];
      this.measure = document.createElement('canvas').getContext('2d');
      this.measure.font = LABEL_FONT;
      this.widths = new Map();

      this.bindInput();
      new ResizeObserver(() => this.onResize()).observe(root);
    }

    // ---- geometry ----
    get w() { return this.root.clientWidth; }
    get h() { return this.root.clientHeight; }

    anchor() {
      const lookAhead = this.opts.rotate && this.opts.follow && this.player;
      return { x: this.w / 2, y: lookAhead ? this.h * 0.6 : this.h / 2 };
    }

    toScreen(u, v) {
      const a = this.anchor();
      const dx = (u - this.cu) * this.s, dy = (v - this.cv) * this.s;
      const c = Math.cos(this.theta), s = Math.sin(this.theta);
      return { x: a.x + dx * c - dy * s, y: a.y + dx * s + dy * c };
    }

    toMap(px, py) {
      const a = this.anchor();
      const dx = px - a.x, dy = py - a.y;
      const c = Math.cos(-this.theta), s = Math.sin(-this.theta);
      return { u: this.cu + (dx * c - dy * s) / this.s, v: this.cv + (dx * s + dy * c) / this.s };
    }

    visibleRect() {
      const pts = [this.toMap(0, 0), this.toMap(this.w, 0), this.toMap(0, this.h), this.toMap(this.w, this.h)];
      return {
        u0: Math.min(...pts.map((p) => p.u)), u1: Math.max(...pts.map((p) => p.u)),
        v0: Math.min(...pts.map((p) => p.v)), v1: Math.max(...pts.map((p) => p.v)),
      };
    }

    get ppm() { return this.proj ? this.s * this.proj.unitsPerMeter : 1; }
    // Some drawings extend past the tile bounds (notably Terminal). Keep
    // the whole drawing and any floor tiles visible in the same overview.
    get fitRect() {
      const a = this.mapRect, b = this.svgRect;
      if (!this.useSvg || !this.def?.svgBounds) return a;
      const u0 = Math.min(a.u0, b.u0), v0 = Math.min(a.v0, b.v0);
      return { u0, v0, w: Math.max(a.u1, b.u1) - u0, h: Math.max(a.v1, b.v1) - v0 };
    }
    fitPpm(r = this.fitRect) {
      if (!this.proj) return 1;
      return Math.min(this.w / r.w, this.h / r.h) * 0.96 * this.proj.unitsPerMeter;
    }
    minPpm() { return this.fitPpm() * 0.6; }
    defaultFollowPpm() { return clamp(Math.min(this.w, this.h) / (this.opts.span > 0 ? this.opts.span : FOLLOW_SPAN_M), this.fitPpm(), PPM_MAX); }
    // Zoomed in far enough for place names (when they are only wanted close up).
    // With a raid view set, that means clearly closer than the raid view (one zoom step in).
    zoomedIn() { return Math.min(this.w, this.h) / this.ppm <= (this.opts.span > 0 ? Math.min(PLACE_SPAN_M, this.opts.span * 0.76) : PLACE_SPAN_M); }

    // The default window leaves 322 px of map height. In smaller views shrink the
    // symbols by up to 40%, restoring their full size between 2 and 4 px/metre.
    sizeMarkers() {
      const small = clamp((320 - Math.min(this.w, this.h)) / 100, 0, 1);
      const far = clamp((4 - this.ppm) / 2, 0, 1);
      const scale = 1 - 0.4 * small * far;
      if (scale === this.iconScale) return;
      this.iconScale = scale;
      this.glyphScale = Math.max(0.75, scale);
      this.labelScale = Math.max(0.9, scale);
      this.root.style.setProperty('--marker-scale', scale);
      this.root.style.setProperty('--glyph-scale', this.glyphScale);
      this.root.style.setProperty('--label-scale', this.labelScale);
      this.root.classList.toggle('small-markers', scale < 1);
    }

    // Half the size of an arrow at the edge, and from the usable map boundary to the arrow frame.
    get edgeRadius() { return Math.max(6, 9 * this.iconScale); }
    get edgePad() { return this.edgeRadius + 6; }

    setPpm(ppm) {
      if (!this.proj) return;
      this.s = clamp(ppm, this.minPpm(), PPM_MAX) / this.proj.unitsPerMeter;
    }

    // ---- content ----
    setOptions(opts, resetZoom = false) {
      const styleChanged = opts.style !== undefined && opts.style !== this.opts.style;
      const rotateChanged = opts.rotate !== undefined && opts.rotate !== this.opts.rotate;
      const followWas = this.opts.follow;
      const zoomChanged = resetZoom || (opts.overview !== undefined && opts.overview !== this.opts.overview)
        || (opts.span !== undefined && opts.span !== this.opts.span);
      Object.assign(this.opts, opts);
      if (zoomChanged) {
        this.cancelZoom();
        this.followPpm = this.opts.savedPpm || null;
        this.spanDue = !!(this.player && !this.opts.follow && !this.opts.overview);
      }
      // Apply any width change deferred while the user was looking elsewhere.
      if (this.spanDue && this.opts.follow && !followWas) {
        this.spanDue = false;
        if (this.player && !this.fitted) this.zoomTo(this.followPpm || this.defaultFollowPpm());
      }
      this.playerEl.classList.toggle('as-dot', this.opts.marker !== 'arrow');
      if (styleChanged && this.bundle) this.buildImagery();
      if ((zoomChanged && (this.opts.overview || !this.player)) || (styleChanged && this.fitted)) { this.fit(); return; }
      if (rotateChanged || opts.follow) this.applyFollow(zoomChanged);
      this.layout();
    }

    setMap(bundle, savedPpm = this.opts.savedPpm) {
      this.cancelZoom();
      this.bundle = bundle;
      this.def = bundle ? bundle.def : null;
      this.items = [];
      this.target = null;
      this.player = null;
      this.setWalls(null);
      this.trail = [];
      this.live = [];
      this.setFriends([]); // positions on another map
      this.floor = -1;
      this.floorAuto = true;
      this.heading = null;
      this.theta = 0;
      this.markersEl.textContent = '';
      this.zonesG.textContent = '';
      this.fitPts = null;
      this.setRoute(null);
      if (!bundle) { this.proj = null; this.shadow.textContent = ''; this.layout(); return; }
      this.proj = Geo.createProjection(this.def);
      this.mapRect = this.proj.rectOf(this.def.bounds);
      this.svgRect = this.proj.rectOf(this.def.svgBounds || this.def.bounds);
      this.followPpm = savedPpm || null;
      this.buildImagery();
      this.fit();
    }

    buildImagery() {
      const def = this.def;
      this.shadow.textContent = '';
      this.svgGroups = [];
      this.indoorShapes = null;
      this.useSvg = !!(this.bundle.svg && (this.opts.style !== 'tile' || !def.tilePath));
      const tileCfg = { tileSize: def.tileSize || 256, minZoom: def.minZoom || 0, maxZoom: def.maxZoom || 5, rect: this.mapRect };
      this.tileCfg = tileCfg;
      if (this.useSvg) {
        this.baseTiles.set(null);
        const style = document.createElement('style');
        style.textContent = 'svg{position:absolute;left:0;top:0;width:100%;height:100%;overflow:visible}' +
          '.mm-hidden{display:none}.mm-dim{opacity:.45}';
        const outer = svgEl('svg');
        try {
          const doc = new DOMParser().parseFromString(this.bundle.svg, 'image/svg+xml');
          const inner = doc.documentElement;
          if (inner && inner.nodeName.toLowerCase() === 'svg' && !doc.querySelector('parsererror')) {
            sanitizeSvg(inner);
            const vb = inner.getAttribute('viewBox');
            if (vb) outer.setAttribute('viewBox', vb);
            const node = document.importNode(inner, true);
            outer.appendChild(node);
            this.svgGroups = Array.from(node.children).filter((c) => c.nodeName.toLowerCase() === 'g' && c.id);
          } else {
            this.useSvg = false;
          }
        } catch (e) {
          this.useSvg = false;
        }
        if (this.useSvg) this.shadow.append(style, outer);
      }
      if (!this.useSvg) this.baseTiles.set(def.tilePath, tileCfg);
      this.svgHost.style.display = this.useSvg ? '' : 'none';
      this.applyFloor();
    }

    floorName(idx) {
      if (!this.def) return '';
      if (idx < 0) return this.def.layerLabel || 'Ground';
      return this.def.layers[idx] ? this.def.layers[idx].name : '';
    }

    setFloor(idx, auto) {
      this.floorAuto = !!auto;
      if (auto) idx = this.player && this.def ? Geo.floorForPoint(this.def, this.player) : -1;
      if (idx !== this.floor) { this.floor = idx; this.applyFloor(); this.layout(); }
      if (this.hooks.onFloor) this.hooks.onFloor(this.floor, this.floorAuto);
    }

    applyFloor() {
      const def = this.def;
      if (!def) return;
      const layer = this.floor >= 0 ? def.layers[this.floor] : null;
      let floorTiles = null;
      if (this.useSvg) {
        const baseName = def.svgLayer;
        const isBase = (g) => !baseName || g.id === baseName || g.dataset.keepWithGroup === baseName;
        const hasBase = this.svgGroups.some(isBase);
        const svgFloor = layer && layer.svgLayer && this.svgGroups.some((g) => g.id === layer.svgLayer) ? layer.svgLayer : null;
        for (const g of this.svgGroups) {
          const base = !hasBase || isBase(g);
          const onFloor = svgFloor && (g.id === svgFloor || g.dataset.keepWithGroup === svgFloor);
          g.classList.toggle('mm-hidden', !(base || onFloor));
          g.classList.toggle('mm-dim', !!layer && base && !onFloor);
        }
        if (layer && !svgFloor && layer.tilePath) floorTiles = layer.tilePath;
      } else {
        if (layer && layer.tilePath) floorTiles = layer.tilePath;
        this.baseTiles.el.classList.toggle('mm-dim', !!floorTiles);
      }
      this.floorTiles.set(floorTiles, this.tileCfg);
      this.floorTiles.el.style.display = floorTiles ? '' : 'none';
    }

    // items: [{ id, kind:'quest'|'extract'|'transit'|'spawn'|'place', x, y, z, top, bottom, label, cls, outline, tracked, hollow, glyph, data }]
    setItems(items) {
      this.items = items;
      this.markersEl.textContent = '';
      this.zonesG.textContent = '';
      const prio = { pack: -0.5, quest: 0, extract: 1, transit: 2, place: 3 };
      for (const it of items) {
        const p = this.proj.project(it.x, it.z);
        it.u = p[0]; it.v = p[1];
        it.prio = (it.tracked ? -1 : prio[it.kind] != null ? prio[it.kind] : 4);
        const m = el('div', 'mk mk-' + it.kind + (it.cls ? ' ' + it.cls : ''));
        m.dataset.id = it.id;
        if (it.kind !== 'place') {
          const ico = el('i', 'mk-ico');
          if (it.glyph) ico.textContent = it.glyph;
          m.appendChild(ico);
          it.lvl = el('b', 'mk-lvl');
          m.appendChild(it.lvl);
        }
        if (it.label) {
          it.lbl = el('span', 'mk-lbl', it.label);
          m.appendChild(it.lbl);
          let w = this.widths.get(it.label);
          if (w == null) { w = this.measure.measureText(it.label).width; this.widths.set(it.label, w); }
          it.lblW = w + (it.kind === 'place' ? 0 : 8);
        }
        it.el = m;
        this.markersEl.appendChild(m);
        if (it.ring > 1.5) {
          // how far off the place can be (the backpack, dropped between two screenshots)
          const ring = svgEl('circle', 'mm-pack-ring');
          ring.setAttribute('cx', it.u); ring.setAttribute('cy', it.v); ring.setAttribute('r', it.ring * this.proj.unitsPerMeter);
          this.zonesG.appendChild(ring);
        }
        if (it.outline && it.outline.length >= 3) {
          const poly = svgEl('polygon', 'mm-zone' + (it.cls ? ' ' + it.cls : ''));
          poly.setAttribute('points', it.outline.map((q) => this.proj.project(q[0], q[1]).join(',')).join(' '));
          it.poly = poly;
          this.zonesG.appendChild(poly);
        }
      }
      this.layout();
    }

    setFriends(list) {
      const now = Date.now();
      const old = new Map(this.friends.map((f) => [f.id, f]));
      this.friends = (list || []).map((f) => Object.assign({}, f));
      if (!this.proj) { this.friendsEl.textContent = ''; return; }
      let changed = false;
      for (const f of this.friends) {
        const o = old.get(f.id);
        old.delete(f.id);
        if (o && o.el) { f.el = o.el; f.svg = o.svg; f.fov = o.fov; f.name = o.name; f.ring = o.ring; } else {
          changed = true;
          f.el = el('div', 'mm-friend');
          f.el.innerHTML = '<svg viewBox="-12 -12 24 24" width="26" height="26"><path class="mm-ffov" d="M0 0 L-17 -22 A28 28 0 0 1 17 -22 Z"/><circle class="mm-fdot" r="5.2"/></svg>';
          f.svg = f.el.firstChild; f.fov = f.svg.firstChild;
          f.name = el('span', 'mm-fname', '');
          f.el.appendChild(f.name);
          this.friendsEl.appendChild(f.el);
        }
        if (o && (o.stale !== f.stale || o.close !== f.close)) changed = true;
        f.el.className = 'mm-friend' + (f.stale ? ' stale' : '') + (f.close ? ' close' : '');
        f.el.style.setProperty('--fc', f.colour);
        if (o && o.label === f.label && o.edge === f.edge && o.close === f.close) {
          f.labelWidth = o.labelWidth; f.shortWidth = o.shortWidth;
        } else {
          this.measure.font = '700 ' + (f.close ? '11.5' : '10') + 'px ' + FONT;
          const width = text => Math.ceil(this.measure.measureText(text).width) + (f.close ? 10 : 2);
          f.labelWidth = width(f.label); f.shortWidth = width(f.edge);
          this.measure.font = LABEL_FONT;
        }
        f.fov.style.display = f.yaw == null ? 'none' : '';
        if (f.r > 3) {
          if (!f.ring) { f.ring = svgEl('circle', 'mm-friend-ring'); this.friendRings.appendChild(f.ring); }
          f.ring.setAttribute('r', f.r * this.proj.unitsPerMeter);
          f.ring.style.stroke = f.colour;
        } else if (f.ring) { f.ring.remove(); f.ring = null; }
      }
      for (const o of old.values()) { if (o.el) o.el.remove(); if (o.ring) o.ring.remove(); changed = true; }
      this.placeFriends();
      this.runFriends();
      if (changed || (this.friends.length && now - (this.friendEdgesAt || 0) > 250)) {
        this.friendEdgesAt = now;
        this.placeLabels();
      }
    }

    // Puts every friend where they are taken to be right now.
    placeFriends() {
      if (!this.proj) return;
      const now = Date.now();
      for (const f of this.friends) {
        const at = f.glide ? f.glide.at(now) : f;
        const p = this.proj.project(at.x, at.z);
        f.u = p[0]; f.v = p[1];
        f.el.style.left = f.u * this.s + 'px';
        f.el.style.top = f.v * this.s + 'px';
        if (at.yaw != null) {
          const a = (at.yaw * Math.PI) / 180;
          const q = this.proj.project(at.x + Math.sin(a) * 10, at.z + Math.cos(a) * 10);
          f.svg.style.transform = 'rotate(' + ((Math.atan2(q[1] - p[1], q[0] - p[0]) * 180) / Math.PI + 90).toFixed(1) + 'deg)';
        }
        if (f.ring) { f.ring.setAttribute('cx', f.u); f.ring.setAttribute('cy', f.v); }
      }
    }

    frameClearance(p, w, bottom) {
      return Math.min(p.x, w - p.x, p.y - (this.infoHeight || 0), bottom - p.y) - this.edgePad;
    }

    markerInView(p, w, bottom, edgeTag) {
      if (p.x < 0 || p.x > w || p.y < 0 || p.y > bottom) return false;
      if (!this.player || this.opts.show?.edges === false) return true;
      if (edgeTag && this.opts.follow && this.frameClearance(p, w, bottom) < 0) return false;
      if (p.y < this.infoHeight && p.x > w - this.infoWidth) return false;
      return !this.panels?.some(b => p.x >= b.x0 && p.x <= b.x1 && p.y >= b.y0 && p.y <= b.y1);
    }

    placeFriendNames(placed, w, h) {
      const bottom = h - (this.insetBottom || 0);
      for (const f of this.friends) {
        const p = f.screen;
        if (!this.markerInView(p, w, bottom, f.edge)) { f.name.hidden = true; continue; }
        let box = MMFriends.nameBox(p, f.labelWidth * this.labelScale, w, bottom, placed);
        const label = box ? f.label : f.edge;
        if (!box) box = MMFriends.nameBox(p, f.shortWidth * this.labelScale, w, bottom, placed, 12, true);
        f.name.hidden = !box;
        if (!box) continue;
        placed.push(box);
        if (f.name.textContent !== label) f.name.textContent = label;
        const dx = Math.round((box.x0 + box.x1) / 2 - p.x), dy = Math.round(box.y0 - p.y);
        f.name.style.transform = 'rotate(var(--unrot, 0deg)) translate(calc(-50% + ' + dx + 'px), ' + dy + 'px)';
      }
    }

    // Keeps them moving, thirty times a second, for as long as one of them is.
    runFriends() {
      if (this.friendTimer || !this.friends.some((f) => f.glide && f.glide.moving(Date.now()))) return;
      this.friendTimer = setTimeout(() => {
        this.friendTimer = 0;
        if (!this.proj || !this.friends.length) return;
        this.placeFriends();
        if (!this.liveFrame) this.placeLabels();
        this.runFriends();
      }, 33);
    }

    // The quest route: a line through these places ([[x, z], ...]), or none.
    setRoute(pts, cls) {
      const on = !!(this.proj && pts && pts.length > 1);
      const text = on ? pts.map((p) => this.proj.project(p[0], p[1]).join(',')).join(' ') : '';
      for (const l of [this.routeEdge, this.routeLine]) {
        l.setAttribute('points', text);
        l.style.display = on ? '' : 'none';
        l.classList.toggle('dim', cls === 'dim');
      }
    }

    setTarget(item) {
      this.target = item || null;
      for (const it of this.items) {
        const on = it === this.target;
        if (it.el) it.el.classList.toggle('tracked', on);
        if (it.poly) it.poly.classList.toggle('tracked', on);
        if (it.kind === 'quest') it.prio = on ? -1 : 0;
      }
      this.layout();
    }

    // trail: the corrected path up to the last true position; live: the estimated points since (the
    // caller goes on adding to that list)
    setPlayer(player, trail, live) {
      const first = !this.player && !!player;
      this.player = player || null;
      this.trail = trail || [];
      this.live = live || [];
      this.liveCount = null;
      if (this.floorAuto) {
        const f = this.player && this.def ? Geo.floorForPoint(this.def, this.player) : -1;
        if (f !== this.floor) { this.floor = f; this.applyFloor(); }
        if (this.hooks.onFloor) this.hooks.onFloor(this.floor, true);
      }
      if (this.player) this.applyFollow(first);
      else { this.theta = 0; this.heading = null; }
      this.layout();
    }

    // Project the private, local wall segments once. The existing map transform
    // handles heading, zoom and pan for both satellite and drawing views.
    setWalls(layer) {
      this.wallLayer = this.proj ? layer : null;
      if (!this.wallLayer) {
        this.wallPath.removeAttribute('d');
        return;
      }
      this.wallFloor = Geo.floorForPoint(this.def, layer);
      const d = [], coords = layer.lines;
      for (let i = 0; i < coords.length; i += 4) {
        const a = this.proj.project(coords[i], coords[i + 1]);
        const b = this.proj.project(coords[i + 2], coords[i + 3]);
        d.push('M', a[0], a[1], 'L', b[0], b[1]);
      }
      this.wallPath.setAttribute('d', d.join(' '));
      this.placeWalls();
    }

    placeWalls() {
      const w = this.wallLayer, p = this.player;
      if (!w) return;
      const visible = p && this.opts.show.walls && this.wallFloor === this.floor &&
        Math.hypot(w.x - p.x, w.z - p.z) <= w.radius;
      this.wallPath.style.display = visible ? '' : 'none';
    }

    // The arrow, the margin around an estimated position and the line to the destination.
    placePlayer() {
      if (!this.proj) return;
      this.placeWalls();
      const pl = this.player;
      if (!pl) {
        this.playerEl.style.display = 'none';
        this.estRing.style.display = 'none'; this.estLine.style.display = 'none'; this.targetLine.style.display = 'none';
        return;
      }
      const s = this.s;
      const p = this.proj.project(pl.x, pl.z);
      this.playerEl.style.display = '';
      this.playerEl.style.left = p[0] * s + 'px';
      this.playerEl.style.top = p[1] * s + 'px';
      const deg = this.heading != null ? (this.heading * 180) / Math.PI + 90 : 0;
      this.playerEl.style.transform = 'rotate(' + deg + 'deg)';
      this.playerEl.classList.toggle('no-heading', this.heading == null);
      this.playerEl.classList.toggle('estimated', pl.r > 0);
      if (pl.r > 0) {
        this.estRing.setAttribute('cx', p[0]); this.estRing.setAttribute('cy', p[1]);
        this.estRing.setAttribute('r', pl.r * this.proj.unitsPerMeter);
        this.estRing.style.display = '';
        const last = this.opts.show.trail !== false && this.trail.length ? this.trail[this.trail.length - 1] : null;
        if (last) this.updateLiveLine(last, p);
        this.estLine.style.display = last ? '' : 'none';
      } else {
        this.estRing.style.display = 'none'; this.estLine.style.display = 'none';
      }
      if (this.target) {
        this.targetLine.setAttribute('x1', p[0]); this.targetLine.setAttribute('y1', p[1]);
        this.targetLine.setAttribute('x2', this.target.u); this.targetLine.setAttribute('y2', this.target.v);
        this.targetLine.style.display = '';
      } else {
        this.targetLine.style.display = 'none';
      }
    }

    // The renderer appends to live until setPlayer starts a new trail. Project
    // each saved point once and move only the final point between additions.
    updateLiveLine(last, end) {
      const points = this.estLine.points;
      const append = (x, z) => {
        const point = this.vec.createSVGPoint();
        [point.x, point.y] = this.proj.project(x, z);
        points.appendItem(point);
      };
      if (this.liveCount == null || this.liveCount > this.live.length) {
        points.clear();
        append(last[0], last[1]);
        this.liveCount = 0;
      } else if (this.liveCount < this.live.length) {
        points.removeItem(points.numberOfItems - 1);
      }
      while (this.liveCount < this.live.length) {
        const q = this.live[this.liveCount++];
        append(q[0], q[1]);
      }
      if (points.numberOfItems === this.liveCount + 1) points.appendItem(this.vec.createSVGPoint());
      const tip = points.getItem(points.numberOfItems - 1);
      tip.x = end[0]; tip.y = end[1];
    }

    // Position between screenshots (an estimate from the movement keys): r is its margin in metres.
    setLivePosition(x, z, r) {
      if (!this.player || !this.proj) return;
      this.player = Object.assign({}, this.player, { x, z, r });
      this.placePlayer();
      if (this.opts.follow) { const p = this.proj.project(x, z); this.cu = p[0]; this.cv = p[1]; }
      this.requestTransform();
    }

    // Facing between screenshots: only the arrow turns (and the map, in heading-up mode).
    setLiveFacing(q) {
      if (!this.player || !this.proj) return;
      this.player = Object.assign({}, this.player, { q });
      const ang = Geo.headingAngle(this.proj, this.player, q);
      if (ang == null) return;
      this.heading = ang;
      this.playerEl.style.transform = 'rotate(' + ((ang * 180) / Math.PI + 90) + 'deg)';
      this.playerEl.classList.remove('no-heading');
      if (!this.opts.rotate) return;
      this.theta = -Math.PI / 2 - ang;
      this.requestTransform();
    }

    requestTransform() {
      if (this.liveFrame) return;
      this.liveFrame = requestAnimationFrame(() => {
        this.liveFrame = 0;
        this.applyTransform();
      });
    }

    // Centre on the player (and turn the map when heading-up is on).
    applyFollow(first) {
      if (!this.proj) return;
      if (!this.player) { this.theta = 0; return; }
      const p = this.proj.project(this.player.x, this.player.z);
      const ang = Geo.headingAngle(this.proj, this.player, this.player.q);
      this.heading = ang;
      this.theta = this.opts.rotate && this.heading != null ? -Math.PI / 2 - this.heading : 0;
      if (!this.opts.follow) return;
      this.cu = p[0]; this.cv = p[1];
      if (first || this.fitted) { this.setPpm(this.followPpm || this.defaultFollowPpm()); this.fitted = false; }
    }

    // Show these places ([{ x, z }]) instead of the whole map, at least `span` metres of it.
    fitTo(pts, span) {
      this.fitPts = pts && pts.length ? { pts, span } : null;
      this.fit();
    }

    fit() {
      if (!this.proj) return;
      this.cancelZoom();
      const r = this.fitRect;
      this.cu = r.u0 + r.w / 2; this.cv = r.v0 + r.h / 2;
      this.theta = 0;
      this.s = this.fitPpm(r) / this.proj.unitsPerMeter;
      if (this.fitPts && this.w && this.h) {
        const q = this.fitPts.pts.map((p) => this.proj.project(p.x, p.z));
        const us = q.map((p) => p[0]), vs = q.map((p) => p[1]);
        const u0 = Math.min(...us), u1 = Math.max(...us), v0 = Math.min(...vs), v1 = Math.max(...vs);
        this.cu = (u0 + u1) / 2; this.cv = (v0 + v1) / 2;
        const least = this.fitPts.span * this.proj.unitsPerMeter;
        this.s = Math.min((this.w - 44) / Math.max(u1 - u0, least), (this.h - 44) / Math.max(v1 - v0, least * this.h / this.w));
      }
      this.fitted = true;
      this.layout();
    }

    centerOnGame(x, z) {
      if (!this.proj) return;
      const p = this.proj.project(x, z);
      this.cu = p[0]; this.cv = p[1];
      this.applyTransform();
    }

    // Is the player inside a building, as far as the map can tell? On an upper floor or in a
    // basement that the map gives an outline for: yes (a floor that is only a height band across
    // the whole map says nothing: a hill is that high too). Otherwise: when standing on one of the
    // shapes the drawing marks as a building, its floor or a structure. (The satellite style has
    // no shapes: floors only.)
    indoors() {
      if (!this.player || !this.proj || !this.def) return false;
      const y = this.player.y, px = this.player.x, pz = this.player.z;
      if (y != null) {
        for (const l of this.def.layers || []) {
          for (const ex of l.extents || []) {
            if (!ex.bounds || !ex.height || !(y >= ex.height[0] && y < ex.height[1])) continue;
            for (const b of ex.bounds) {
              if (px >= Math.min(b[0][0], b[1][0]) && px <= Math.max(b[0][0], b[1][0]) && pz >= Math.min(b[0][1], b[1][1]) && pz <= Math.max(b[0][1], b[1][1])) return true;
            }
          }
        }
      }
      if (!this.useSvg) return false;
      const outer = this.shadow.querySelector('svg');
      if (!outer || !outer.viewBox || !outer.viewBox.baseVal || !outer.viewBox.baseVal.width) return false;
      try {
        if (!this.indoorShapes) {
          // once per map: every such shape of the ground level, with its box in the drawing's own coordinates
          const other = new Set((this.def.layers || []).map((l) => l.svgLayer).filter(Boolean));
          const toOuter = outer.getScreenCTM().inverse();
          this.indoorShapes = [];
          for (const g of outer.querySelectorAll('g.building, g.floor, g.structure')) {
            let top = g;
            while (top.parentNode && !this.svgGroups.includes(top)) top = top.parentNode;
            if (other.has(top.id) || other.has(top.dataset && top.dataset.keepWithGroup)) continue; // another floor
            for (const s of g.querySelectorAll('path, rect, polygon, circle, ellipse')) {
              const ctm = s.getScreenCTM();
              if (!ctm) continue;
              const paint = getComputedStyle(s);
              if (paint.fill === 'none' || +paint.fillOpacity === 0) continue; // an outline only (a fence, a yard): not a roof over your head
              const m = toOuter.multiply(ctm), b = s.getBBox();
              const xs = [], ys = [];
              for (const [px, py] of [[b.x, b.y], [b.x + b.width, b.y], [b.x, b.y + b.height], [b.x + b.width, b.y + b.height]]) {
                const q = new DOMPoint(px, py).matrixTransform(m);
                xs.push(q.x); ys.push(q.y);
              }
              this.indoorShapes.push({ s, inv: m.inverse(), x0: Math.min(...xs), x1: Math.max(...xs), y0: Math.min(...ys), y1: Math.max(...ys) });
            }
          }
        }
        const vb = outer.viewBox.baseVal, r = this.svgRect;
        const p = this.proj.project(this.player.x, this.player.z);
        const x = vb.x + ((p[0] - r.u0) / r.w) * vb.width, y = vb.y + ((p[1] - r.v0) / r.h) * vb.height;
        for (const sh of this.indoorShapes) {
          if (x < sh.x0 || x > sh.x1 || y < sh.y0 || y > sh.y1) continue;
          if (sh.s.isPointInFill(new DOMPoint(x, y).matrixTransform(sh.inv))) return true;
        }
      } catch (e) { /* a drawing this cannot be asked of: outdoors */ }
      return false;
    }

    cancelZoom() {
      if (this.zoomAnim) cancelAnimationFrame(this.zoomAnim);
      this.zoomAnim = 0;
      this.spanDue = false;
    }

    // Change the zoom over a moment instead of at once.
    zoomTo(ppm) {
      if (!this.proj) return;
      const from = this.ppm, to = clamp(ppm, this.minPpm(), PPM_MAX);
      this.cancelZoom();
      if (Math.abs(to - from) / from < 0.02 || window.matchMedia?.('(prefers-reduced-motion: reduce)').matches) {
        this.setPpm(to); this.layout(); return;
      }
      const t0 = performance.now(), ms = 450;
      const step = (now) => {
        const k = Math.min(1, (now - t0) / ms), e = k * k * (3 - 2 * k);
        this.setPpm(from * Math.pow(to / from, e));
        if (this.opts.follow && this.player) this.applyFollow(false);
        this.layout();
        this.zoomAnim = k < 1 ? requestAnimationFrame(step) : 0;
      };
      this.zoomAnim = requestAnimationFrame(step);
    }

    // The width the window shows while following has changed (indoors / outdoors): go there
    // smoothly. A zoom set by hand is kept in proportion. While the player looks elsewhere the view
    // is left alone and the change is made up for when it centres again.
    setSpan(span, direction) {
      const was = this.opts.span;
      if (!(span > 0)) return;
      this.opts.span = span;
      if (span === was) {
        // With only one direction enabled, repeated crossings must not
        // multiply the zoom. Return to the target only from the other side.
        const target = this.defaultFollowPpm();
        if (direction === 'in' ? this.ppm >= target : this.ppm <= target) return;
        this.followPpm = null;
      } else if (was > 0 && this.followPpm) this.followPpm *= was / span;
      if (!this.player || this.fitted) return;
      if (this.opts.follow) this.zoomTo(this.followPpm || this.defaultFollowPpm()); else this.spanDue = true;
    }

    // Where a game position is in the view, in pixels; null without a map.
    screenOf(x, z) {
      if (!this.proj) return null;
      const p = this.proj.project(x, z);
      return this.toScreen(p[0], p[1]);
    }

    setOverlays({ width, height }, bottom, ...panels) {
      this.infoWidth = width ? Math.ceil(width) + 4 : 0;
      this.infoHeight = height ? Math.ceil(height) + 1 : 0;
      this.insetBottom = bottom;
      this.panels = panels;
      if (this.proj) this.placeLabels();
    }

    zoomBy(factor, px, py) {
      if (!this.proj) return;
      this.cancelZoom();
      const keep = px != null && !(this.opts.follow && this.player);
      const before = keep ? this.toMap(px, py) : null;
      this.setPpm(this.ppm * factor);
      if (keep) {
        const after = this.toMap(px, py);
        this.cu += before.u - after.u; this.cv += before.v - after.v;
      }
      this.fitted = false;
      this.followPpm = this.ppm;
      this.layout();
      if (this.hooks.onZoom) this.hooks.onZoom(this.ppm);
    }

    onResize() {
      if (!this.proj) return;
      if (this.fitted || this.opts.overview) { this.fit(); return; }
      // Automatic widths are measured across the shorter side. Keep a
      // hand-set scale in pixels per metre instead.
      if (this.opts.follow && this.player && this.opts.span > 0 && !this.followPpm) {
        this.cancelZoom();
        this.setPpm(this.defaultFollowPpm());
      } else this.setPpm(this.ppm);
      this.layout();
    }

    // ---- drawing ----

    // Positions that depend on the zoom level.
    layout() {
      if (!this.proj) { this.world.style.display = 'none'; this.edgesEl.textContent = ''; return; }
      this.sizeMarkers();
      this.world.style.display = '';
      const s = this.s;
      const sr = this.svgRect;
      this.svgHost.style.left = sr.u0 * s + 'px';
      this.svgHost.style.top = sr.v0 * s + 'px';
      this.svgHost.style.width = sr.w * s + 'px';
      this.svgHost.style.height = sr.h * s + 'px';

      // vector overlay covers the map bounds; shapes are in map units
      const r = this.mapRect;
      this.vec.setAttribute('viewBox', r.u0 + ' ' + r.v0 + ' ' + r.w + ' ' + r.h);
      this.vec.style.left = r.u0 * s + 'px';
      this.vec.style.top = r.v0 * s + 'px';
      this.vec.style.width = r.w * s + 'px';
      this.vec.style.height = r.h * s + 'px';

      const show = this.opts.show || {};
      for (const it of this.items) {
        it.el.style.left = it.u * s + 'px';
        it.el.style.top = it.v * s + 'px';
        // exits are outdoor destinations and unlabelled-height place names belong to every floor
        const on = it.noFloor || it.kind === 'extract' || it.kind === 'transit' || Geo.visibleOnFloor(this.def, this.floor, it);
        it.off = !on;
        it.el.classList.toggle('off', !on);
        if (it.poly) it.poly.classList.toggle('off', !on);
        if (it.lvl) {
          let arrow = '';
          const ref = this.player ? this.player.y : null;
          if (ref != null && it.y != null) {
            const gap = !on ? 1.5 : it.kind === 'quest' || this.def?.grid ? 3 : Infinity;
            arrow = it.y > ref + gap ? '\u25B2' : it.y < ref - gap ? '\u25BC' : '';
          }
          it.lvl.textContent = arrow;
        }
      }

      const pts = show.trail === false ? [] : this.trail;
      this.trailLine.setAttribute('points', pts.map((q) => this.proj.project(q[0], q[1]).join(',')).join(' '));
      this.trailLine.style.display = pts.length > 1 ? '' : 'none';
      this.placePlayer();
      this.placeFriends();

      this.applyTransform();
    }

    // Pan / rotation only.
    applyTransform() {
      if (!this.proj) return;
      const a = this.anchor();
      const deg = (this.theta * 180) / Math.PI;
      this.world.style.transform =
        'translate(' + a.x + 'px,' + a.y + 'px) rotate(' + deg + 'deg) translate(' + -this.cu * this.s + 'px,' + -this.cv * this.s + 'px)';
      this.world.style.setProperty('--unrot', -deg + 'deg');
      const vis = this.visibleRect();
      this.baseTiles.update(vis, this.s);
      this.floorTiles.update(vis, this.s);
      this.placeLabels();
    }

    placeLabels(placed = []) {
      const from = this.player && this.screenOf(this.player.x, this.player.z);
      const me = 9 * this.iconScale;
      if (from) placed.push({ x0: from.x - me, x1: from.x + me, y0: from.y - me, y1: from.y + me });
      for (const b of this.panels || []) placed.push({ x0: b.x0 - 4, x1: b.x1 + 4, y0: b.y0 - 4, y1: b.y1 + 4 });

      // Squad and numbered exit dots stay on the map even when their tags move to the frame.
      const W = this.w, H = this.h, otherDots = [], spawns = [];
      if (this.infoWidth) placed.push({ x0: W - this.infoWidth, y0: 0, x1: W, y1: this.infoHeight });
      const reserve = (p, boxes, scale = this.iconScale) => {
        if (p.x < -8 || p.x > W + 8 || p.y < -8 || p.y > H + 8) return;
        const r = 6 * scale;
        const box = { x0: p.x - r, x1: p.x + r, y0: p.y - r, y1: p.y + r };
        boxes.push(box);
        return box;
      };
      for (const it of this.items) {
        const dot = it.kind !== 'place';
        if (!dot && !it.lbl) continue;
        it.screen = this.toScreen(it.u, it.v);
        if (dot && !it.off) it.box = reserve(it.screen, it.ex ? placed : it.kind === 'spawn' && !this.def.grid ? spawns : otherDots, it.glyph ? this.glyphScale : this.iconScale);
      }
      for (const f of this.friends) {
        f.screen = this.toScreen(f.u, f.v);
        reserve(f.screen, placed);
      }
      this.drawEdges(placed, from);
      placed.push(...otherDots);
      this.declutter(placed, spawns);
    }

    // Hide labels that would sit on top of a more important one. They keep clear of
    // spawns where there is room, but a name over a spawn beats no name.
    declutter(placed, spawns) {
      const show = this.opts.show || {};
      const W = this.w, H = this.h;
      const bottom = H - (this.insetBottom || 0);
      const infoLeft = this.infoWidth ? W - this.infoWidth : Infinity;
      const fits = b => b.x0 >= 0 && b.x1 <= W && b.y0 >= 0 && b.y1 < bottom &&
        !(b.x1 > infoLeft && b.y0 < this.infoHeight);
      const free = (b, own, boxes = placed) => !boxes.some(q => q !== own &&
        b.x0 < q.x1 && b.x1 > q.x0 && b.y0 < q.y1 && b.y1 > q.y0);
      if (this.friends.length) this.placeFriendNames(placed, W, H);
      const order = this.items.filter((it) => it.lbl).sort((a, b) => a.prio - b.prio);
      for (const it of order) {
        const wanted = it === this.target ||
          (it.kind === 'quest' ? show.questLabels !== false
            : it.kind === 'place' ? show.labels !== false && !it.off && (!this.opts.placeZoom || this.zoomedIn())
            : it.kind === 'pack' ? true
            : show.extractLabels !== false);
        const sp = it.screen;
        let hide = !wanted || !this.markerInView(sp, W, bottom, it.ex), up = false, dx = 0;
        let labelTop = '';
        if (!hide) {
          const tracked = it === this.target && it.kind === 'quest';
          const half = it.lblW * this.labelScale * (tracked ? 1.1 : 1) / 2 + 2;
          // a name whose marker is in view is pushed back in from the window's edge
          if (2 * half < W - 4) {
            if (sp.x - half < 2) dx = 2 - (sp.x - half); else if (sp.x + half > W - 2) dx = W - 2 - (sp.x + half);
          }
          // under the marker, or above it when that spot is taken
          const exit = it.kind === 'extract' || it.kind === 'transit';
          const line = 14 * this.labelScale, size = it.glyph ? this.glyphScale : this.iconScale;
          const below = (tracked ? 11 : LABEL_GAP[it.kind] || 8) * size, above = 7 * size + line;
          const tops = it.kind === 'place' ? [sp.y - line / 2] : [sp.y + below, sp.y - above];
          if (exit && sp.x + half > infoLeft && sp.y - above < this.infoHeight) tops.push(sp.y + 21);
          // On the grid, a boss or a start can be almost on top of an exit.
          const gridLabel = this.def.grid && exit;
          if (gridLabel && sp.y >= 32) tops.push(sp.y - 31);
          let fallback = null;
          const place = clear => {
            for (const y of tops) {
              // Slide a name into a free gap while keeping it over its own marker.
              for (const shift of it.kind === 'place' ? [0] : [0, -12, 12, -24, 24]) {
                const x = sp.x + dx + shift;
                if (shift && !gridLabel && Math.abs(x - sp.x) > half - 4) continue;
                const c = { x0: x - half, x1: x + half, y0: y, y1: y + line };
                if (!fits(c)) continue;
                if (!fallback && !shift) fallback = c;
                if (!free(c, it.box) || !free(c, it.box, clear)) continue;
                dx += shift;
                return c;
              }
            }
            return null;
          };
          let r = place(spawns) || (spawns.length ? place([]) : null);
          if (!r && it.ex) {
            r = MMFriends.nameBox(sp, 2 * half, W, bottom, placed, line, true);
            if (r) {
              dx = r.x0 + half - sp.x;
              labelTop = Math.round(r.y0 - sp.y) + 'px';
            }
          }
          if (!r && (it.ex || it === this.target)) r = fallback;
          if (r) {
            up = it.kind !== 'place' && r.y0 < sp.y - 8 * size;
            if (gridLabel || r.y0 > sp.y + below) labelTop = Math.round(r.y0 - sp.y) + 'px';
          }
          if (r) placed.push(r); else hide = true;
        }
        if (it.lbl.style.top !== labelTop) it.lbl.style.top = labelTop;
        it.lbl.classList.toggle('mm-hide', hide);
        it.lbl.classList.toggle('mm-up', up && !hide);
        it.lbl.style.transform = dx && !hide ? 'translateX(calc(-50% + ' + Math.round(dx) + 'px))' : '';
      }
    }

    // Arrows for offscreen markers and tags outside the arrow frame.
    drawEdges(placed, from) {
      this.edgesEl.textContent = '';
      if (!from || this.opts.show?.edges === false) return;
      const W = this.w, H = this.h;
      const bottom = H - (this.insetBottom || 0);
      const radius = this.edgeRadius, pad = this.edgePad, sideGap = radius + 3;
      const top = pad + (this.infoHeight || 0), bot = bottom - pad;
      // When panned, place arrows from the frame centre but keep their bearings relative to the player.
      const cx = this.opts.follow ? from.x : W / 2, cy = this.opts.follow ? from.y : (top + bot) / 2;
      const cands = [];
      for (const it of this.items) {
        if ((it.kind !== 'quest' && it.kind !== 'pack') || it.faded) continue;
        const sp = it.screen;
        if (this.markerInView(sp, W, bottom)) continue;
        cands.push({ it, sp, d: Math.hypot(it.x - this.player.x, it.z - this.player.z) });
      }
      // this raid's exits, by the game's own numbers: always
      for (const it of this.items) {
        if (it.kind !== 'extract' || !it.ex) continue;
        const sp = it.screen;
        if (this.markerInView(sp, W, bottom, it.ex)) continue;
        cands.push({ it, sp, d: Math.hypot(it.x - this.player.x, it.z - this.player.z) });
      }
      // the others in the group always get their arrow
      for (const f of this.friends) {
        const sp = f.screen;
        if (this.markerInView(sp, W, bottom, f.edge)) continue;
        cands.push({ it: { kind: 'friend', colour: f.colour, edge: f.edge, stale: f.stale }, sp, d: Math.hypot(f.x - this.player.x, f.z - this.player.z) });
      }
      const must = (c) => c.it.kind === 'friend' || c.it.kind === 'pack' || c.it.kind === 'extract' || c.it === this.target;
      const rank = (c) => (c.it.kind === 'friend' ? -3 : c.it.kind === 'pack' ? -2 : c.it.kind === 'extract' ? -1.5 : c.it === this.target ? -1 : 0);
      cands.sort((a, b) => rank(a) - rank(b) || a.d - b.d);
      // friends, the backpack, the exits and the destination always; of the rest as many as a window of this size has room for
      const musts = cands.filter(must).length;
      const shown = cands.slice(0, musts + clamp(Math.floor((W + H) / 90) - Math.ceil(musts / 2), 2, 10));

      // The arrows sit on a frame just inside the window. Each takes the room of its arrow and its
      // text (the text is always on the inner side); one that would touch another is moved along
      // the frame, round a corner if need be, to the nearest free place. It keeps pointing the true
      // way, since it is turned by the bearing and not by where it sits.
      const fx0 = pad, fy0 = top, fx1 = W - pad, fy1 = bot, fw = fx1 - fx0, fh = fy1 - fy0;
      if (fw < 30 || fh < 30) return;
      const per = 2 * (fw + fh);
      const at = (q) => { // a point of the frame, clockwise from its top left corner
        q = ((q % per) + per) % per;
        if (q < fw) return { x: fx0 + q, y: fy0, edge: 'top' };
        if (q < fw + fh) return { x: fx1, y: fy0 + (q - fw), edge: 'right' };
        if (q < 2 * fw + fh) return { x: fx1 - (q - fw - fh), y: fy1, edge: 'bottom' };
        return { x: fx0, y: fy1 - (q - 2 * fw - fh), edge: 'left' };
      };
      const boxAt = (p, lw) => {
        if (p.edge === 'top' || p.edge === 'bottom') {
          const half = Math.max(radius, lw / 2), c = clamp(p.x, Math.min(half + 2, W / 2), Math.max(W - half - 2, W / 2)); // the text stays inside the window
          const b = { x0: Math.min(c - half, p.x - radius), x1: Math.max(c + half, p.x + radius), lx: c - p.x };
          if (p.edge === 'top') { b.y0 = p.y - radius; b.y1 = p.y + radius + 12; } else { b.y0 = p.y - radius - 12; b.y1 = p.y + radius; }
          return b;
        }
        return p.edge === 'left' ? { x0: p.x - radius, x1: p.x + sideGap + lw, y0: p.y - radius, y1: p.y + radius }
          : { x0: p.x - sideGap - lw, x1: p.x + radius, y0: p.y - radius, y1: p.y + radius };
      };
      const free = (b) => !placed.some((q) => b.x0 < q.x1 + 3 && b.x1 > q.x0 - 3 && b.y0 < q.y1 + 2 && b.y1 > q.y0 - 2);
      if (!this.edgeCtx) { this.edgeCtx = document.createElement('canvas').getContext('2d'); this.edgeCtx.font = '700 9px ' + FONT; }
      for (const c of shown) {
        const bx = c.sp.x - from.x, by = c.sp.y - from.y;
        let dx = c.sp.x - cx, dy = c.sp.y - cy;
        if (!dx && !dy) { dx = bx; dy = by; } // a panel can hide a marker at the frame centre
        let t = Infinity;
        if (dx > 0) t = Math.min(t, (fx1 - cx) / dx); else if (dx < 0) t = Math.min(t, (fx0 - cx) / dx);
        if (dy > 0) t = Math.min(t, (fy1 - cy) / dy); else if (dy < 0) t = Math.min(t, (fy0 - cy) / dy);
        if (!isFinite(t)) continue;
        const x = cx + dx * t, y = cy + dy * t;
        const isExit = c.it.kind === 'extract';
        const metres = c.d >= 1000 ? (c.d / 1000).toFixed(1) + 'k' : String(Math.round(c.d));
        const text = c.it.kind === 'friend' ? c.it.edge : (isExit ? 'EX' + c.it.ex + ' ' : '') + metres;
        const lw = Math.ceil(this.edgeCtx.measureText(text).width) + 2;
        // where the bearing meets the frame, as a distance along it
        const q0 = Math.abs(y - fy0) < 0.5 ? x - fx0 : Math.abs(x - fx1) < 0.5 ? fw + (y - fy0) : Math.abs(y - fy1) < 0.5 ? fw + fh + (fx1 - x) : 2 * fw + fh + (fy1 - y);
        // the nearest free place: what must be shown may go anywhere on the frame, the rest stays near its bearing or is left out
        const reach = must(c) ? per / 2 : 90;
        const step = isExit && this.panels?.length ? 2 : 6;
        let spot = null;
        for (let off = 0; off <= reach && !spot; off += step) {
          for (const sign of off ? [1, -1] : [1]) {
            const p = at(q0 + sign * off), b = boxAt(p, lw);
            if (free(b)) { spot = { p, b }; break; }
          }
        }
        if (!spot && isExit) {
          const b = MMFriends.nameBox({ x, y }, radius + sideGap + lw, W, bottom, placed, 2 * radius, true);
          if (b) {
            const left = b.x0 + b.x1 < W;
            const p = { x: left ? b.x0 + radius : b.x1 - radius, y: b.y0 + radius, edge: left ? 'left' : 'right' };
            spot = { p, b };
          }
        }
        if (!spot) continue;
        placed.push(spot.b);
        const p = spot.p;
        const e = el('div', 'mm-edge' + (c.it === this.target ? ' tracked' : '') + (c.it.kind === 'pack' ? ' pack' : '') + (isExit ? ' exit ' + c.it.cls : ''));
        e.style.left = p.x + 'px'; e.style.top = p.y + 'px';
        const arrow = svgEl('svg');
        arrow.setAttribute('viewBox', '-9 -9 18 18');
        const head = svgEl('path');
        head.setAttribute('d', 'M8.5 0 L-6 -6 L-2.5 0 L-6 6 Z'); // points right; clearly longer than wide
        arrow.appendChild(head);
        if (c.it.kind === 'friend') {
          e.classList.add('friend');
          e.classList.toggle('stale', c.it.stale);
          e.style.setProperty('--fc', c.it.colour);
        }
        arrow.style.transform = 'rotate(' + (Math.atan2(by, bx) * 180) / Math.PI + 'deg)';
        // the text: the game's number for an exit, and the metres, on the inner side of the arrow
        const dist = el('span', null, isExit ? '' : text);
        if (isExit) { dist.appendChild(el('b', null, 'EX' + c.it.ex)); dist.append(' ' + metres); }
        dist.style.transform = p.edge === 'top' ? 'translate(calc(-50% + ' + Math.round(spot.b.lx) + 'px), ' + radius + 'px)'
          : p.edge === 'bottom' ? 'translate(calc(-50% + ' + Math.round(spot.b.lx) + 'px), -' + (radius + 11) + 'px)'
          : p.edge === 'left' ? 'translate(' + sideGap + 'px, -50%)' : 'translate(calc(-100% - ' + sideGap + 'px), -50%)';
        e.append(arrow, dist);
        this.edgesEl.appendChild(e);
      }
    }

    // ---- input ----
    bindInput() {
      const root = this.root;
      let drag = null;
      root.addEventListener('pointerdown', (e) => {
        if (e.button !== 0 || !this.proj) return;
        drag = { x: e.clientX, y: e.clientY, cu: this.cu, cv: this.cv, moved: false, target: e.target };
        root.setPointerCapture(e.pointerId);
      });
      root.addEventListener('pointermove', (e) => {
        if (!drag) return;
        const dx = e.clientX - drag.x, dy = e.clientY - drag.y;
        if (!drag.moved && Math.hypot(dx, dy) < 4) return;
        if (!drag.moved) { drag.moved = true; root.classList.add('dragging'); if (this.hooks.onUserMove) this.hooks.onUserMove(); }
        const c = Math.cos(-this.theta), s = Math.sin(-this.theta);
        this.cu = drag.cu - (dx * c - dy * s) / this.s;
        this.cv = drag.cv - (dx * s + dy * c) / this.s;
        this.fitted = false;
        this.applyTransform();
      });
      const end = (e) => {
        if (!drag) return;
        const d = drag;
        drag = null;
        root.classList.remove('dragging');
        if (root.hasPointerCapture(e.pointerId)) root.releasePointerCapture(e.pointerId);
        if (!d.moved && e.type === 'pointerup') {
          const mk = d.target && d.target.closest ? d.target.closest('.mk[data-id]') : null;
          const item = mk ? this.items.find((it) => it.id === mk.dataset.id) : null;
          if (this.hooks.onPick) this.hooks.onPick(item || null);
        }
      };
      root.addEventListener('pointerup', end);
      root.addEventListener('pointercancel', end);
      root.addEventListener('wheel', (e) => {
        if (this.hooks.canWheel && !this.hooks.canWheel()) return;
        e.preventDefault();
        const r = root.getBoundingClientRect();
        this.zoomBy(Math.exp(-e.deltaY * 0.0016), e.clientX - r.left, e.clientY - r.top);
      }, { passive: false });
      root.addEventListener('mousemove', (e) => {
        if (drag && drag.moved) return;
        const mk = e.target.closest ? e.target.closest('.mk[data-id]') : null;
        const item = mk ? this.items.find((it) => it.id === mk.dataset.id) : null;
        if (this.hooks.onHover) this.hooks.onHover(item || null, e);
      });
      root.addEventListener('mouseleave', () => { if (this.hooks.onHover) this.hooks.onHover(null); });
    }
  }

  // Full size, as in style.css, until sizeMarkers() finds a small view.
  Object.assign(MapView.prototype, { iconScale: 1, glyphScale: 1, labelScale: 1 });

  window.MMMapView = MapView;
})();
