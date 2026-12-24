/*
 * kamasutra launcher - frontend.
 * Talks to the Rust backend through Tauri's global IPC (window.__TAURI__).
 * Opened in a plain browser it falls back to a scripted mock driven by the
 * query string (?mock=ready|downloading|patching|assets|error|running|...),
 * used only for previewing and screenshots.
 */
(function () {
  'use strict';

  var TAURI = window.__TAURI__;
  var IS_TAURI = !!(TAURI && TAURI.core && TAURI.core.invoke);

  // ------------------------------------------------------------------ dom
  function $(sel) { return document.querySelector(sel); }
  function $all(sel, root) { return Array.prototype.slice.call((root || document).querySelectorAll(sel)); }

  var body = document.body;
  var panel = $('#panel');
  var settingsView = $('#settings-view');
  var mainView = $('#main-view');

  var bar = $('#bar');
  var helloName = $('#hello-name');
  var chip = $('#settings-chip');

  var playBtn = $('#play');
  var playLabelEl = $('#play-label');
  var playMetaEl = $('#play-meta');
  var btnVerify = $('#btn-verify');
  var btnFolder = $('#btn-folder');
  var playtimeEl = $('#playtime-value');

  var overallPct = $('#overall-pct');
  var overallBar = $('#overall-bar');
  var overallFill = $('#overall-fill');
  var activityEl = $('#activity');
  var logLink = $('#log-link');

  var scrim = $('#scrim');
  var logBody = $('#log-body');
  var logCopy = $('#log-copy');
  var logClose = $('#log-close');
  var logNote = $('#log-note');
  var toastEl = $('#toast');

  var elXmx = $('#f-xmx'), elXms = $('#f-xms'), elPresets = $('#f-presets');
  var xmxValue = $('#f-xmx-value'), xmsValue = $('#f-xms-value');
  var wInput = $('#f-width'), hInput = $('#f-height');
  var sizeValue = $('#f-size-value');
  var javaInput = $('#f-javapath'), javaInfo = $('#f-java-info'), javaHint = $('#f-java-hint');
  var clientInput = $('#f-clientdir'), clientHint = $('#f-client-hint');
  var authlibBtn = $('#btn-authlib'), authlibInfo = $('#f-authlib-info'), authlibHint = $('#f-authlib-hint');
  var authlibBusy = false;
  var assetsInput = $('#f-assetsdir'), assetsHint = $('#f-assets-hint');
  var gameInput = $('#f-gamedir'), gameHint = $('#f-game-hint');
  var settingsForm = $('#settings-form');
  var settingsBack = $('#settings-back');
  var settingsClose = $('#settings-close');
  var settingsReset = $('#settings-reset');
  var settingsApply = $('#settings-apply');
  var formError = $('#form-error');
  var formScroll = $('#form-scroll');

  var stepEls = {};
  $all('#steps .step').forEach(function (el) {
    stepEls[el.dataset.id] = {
      el: el,
      title: el.querySelector('.st-title'),
      detail: el.querySelector('.st-detail'),
      status: null,
      titleText: null,
      detailText: null
    };
  });

  // -------------------------------------------------------------- helpers
  function setText(el, text) {
    if (el && el.textContent !== text) el.textContent = text;
  }
  function setAttr(el, name, value) {
    if (el && el.getAttribute(name) !== value) el.setAttribute(name, value);
  }
  function fmtErr(e) {
    if (!e) return 'Something went wrong.';
    if (typeof e === 'string') return e;
    if (e.message) return String(e.message);
    return String(e);
  }

  var toastTimer = 0;
  function toast(text, kind) {
    toastEl.textContent = text;
    toastEl.className = 'show' + (kind === 'warn' ? ' warn' : '');
    window.clearTimeout(toastTimer);
    toastTimer = window.setTimeout(function () { toastEl.className = ''; }, 2800);
  }

  // ----------------------------------------------------------------- mock
  var MOCK = (function () {
    if (IS_TAURI) return null;
    var q = new URLSearchParams(location.search);
    var kind = q.get('mock') || 'ready';
    var elyPatch = q.get('ely') === '1';
    var seq = 0;
    var listener = null;
    var savedCfg = null;

    var LOGS = [
      '22:41:07  setup started',
      '22:41:07  java: 17.0.21 (C:\\Program Files\\Eclipse Adoptium\\jdk-17.0.21.10002-hotspot\\bin\\java.exe)',
      '22:41:07  client jar: https://piston-data.mojang.com/v1/objects/0c3ec587af28e5a785c0b4a7b8a30f9a8f78f838/client.jar',
      '22:41:11  autopatch 1/18 keyboard',
      '22:41:12  autopatch 18/18 loading overlay: draw',
      '22:41:13  autopatch finished: 18 hooks, 21001 entries in 3.7s',
      '22:41:13  libraries: verified 40 jars',
      '22:41:14  natives ready: 22 dll files (0 refreshed)',
      '22:41:14  assets: 3600 objects already present',
      '22:41:14  pipeline finished in 7.2s'
    ];

    var PATHS = {
      data: 'C:\\Users\\egop\\AppData\\Roaming\\kmstr-launcher',
      game: 'C:\\Users\\egop\\AppData\\Roaming\\ElyPrismLauncher\\instances\\1.20.1(2)\\minecraft',
      assets: 'C:\\Users\\egop\\AppData\\Roaming\\ElyPrismLauncher\\assets',
      client: 'C:\\Users\\egop\\kmstr-client',
      cef: 'C:\\Users\\egop\\kmstr-client\\libs\\cef',
      natives: 'C:\\Users\\egop\\AppData\\Roaming\\kmstr-launcher\\natives',
      libraries: 'C:\\Users\\egop\\AppData\\Roaming\\kmstr-launcher\\libraries',
      versions: 'C:\\Users\\egop\\AppData\\Roaming\\kmstr-launcher\\versions\\1.20.1'
    };
    var JAVA = {
      path: 'C:\\Program Files\\Eclipse Adoptium\\jdk-17.0.21.10002-hotspot\\bin\\java.exe',
      version: '17.0.21',
      major: 17,
      vendor: 'Temurin'
    };

    var config = {
      username: 'egop', xmsMb: 2048, xmxMb: 6144, width: 1280, height: 720,
      javaPath: '', gameDir: '', assetsDir: '', clientDir: 'C:\\Users\\egop\\kmstr-client'
    };
    // Account is picked inside the game client (kmstr\accounts.txt); the
    // launcher only mirrors the active profile name.
    var profile = 'egop';

    var WEIGHTS = { runtime: 0.02, manifest: 0.03, client: 0.19, patch: 0.13, libraries: 0.16, natives: 0.03, assets: 0.44 };
    var TITLES = {
      runtime: 'Java runtime', manifest: 'Version manifest', client: 'Client jar', patch: 'Autopatch',
      libraries: 'Libraries', natives: 'Natives', assets: 'Assets'
    };
    var DONE_DETAIL = {
      runtime: 'Temurin 17.0.21', manifest: '1.20.1', client: '22.0 MB · verified', patch: '18 hooks · 3.7s',
      libraries: '40 jars', natives: '22 DLLs', assets: '3 600 files · cached'
    };
    var ORDER = ['runtime', 'manifest', 'client', 'patch', 'libraries', 'natives', 'assets'];

    function stepsFor(k) {
      var spec = {
        fresh: { active: 'runtime', detail: 'searching', progress: null },
        manifest: { active: 'manifest', detail: 'Mojang', progress: null },
        downloading: { active: 'client', detail: '13.7 / 22.0 MB', progress: 0.62 },
        patching: { active: 'patch', detail: '7 / 18', progress: 7 / 18 },
        libraries: { active: 'libraries', detail: '12 / 40 jars', progress: 0.3 },
        assets: { active: 'assets', detail: '214.6 / 650.0 MB', progress: 0.33 },
        launching: { allDone: true },
        ready: { allDone: true },
        running: { allDone: true },
        error: { allDone: false, doneUntil: 'client', errorAt: 'patch', errorDetail: '3 / 18' }
      }[k] || { allDone: true };

      var activeIdx = spec.active ? ORDER.indexOf(spec.active) : ORDER.length;
      var doneIdx = spec.allDone ? ORDER.length : (spec.doneUntil ? ORDER.indexOf(spec.doneUntil) + 1 : activeIdx);
      return ORDER.map(function (id, i) {
        var st = { id: id, title: TITLES[id], status: 'pending', detail: '', progress: null };
        if (spec.allDone || i < doneIdx) { st.status = 'done'; st.detail = DONE_DETAIL[id]; }
        else if (spec.active && id === spec.active) { st.status = 'active'; st.detail = spec.detail; st.progress = spec.progress; }
        else if (spec.errorAt && id === spec.errorAt) { st.status = 'error'; st.detail = spec.errorDetail; }
        return st;
      });
    }

    function percentOf(steps) {
      var sum = 0;
      steps.forEach(function (s) {
        var p = s.status === 'done' || s.status === 'skipped' ? 1 : (s.status === 'active' ? (s.progress == null ? 0.12 : s.progress) : 0);
        sum += WEIGHTS[s.id] * p;
      });
      return Math.max(0, Math.min(1, sum));
    }

    var ACTIVITY = {
      fresh: 'Checking Java runtime',
      manifest: 'Reading version manifest',
      downloading: 'Downloading vanilla 1.20.1 jar',
      patching: 'Autopatch: shield: layer',
      libraries: 'Downloading lwjgl (12/40)',
      assets: 'Downloading assets',
      launching: 'Ready when you are',
      ready: 'Ready when you are',
      running: 'Playing as egop',
      error: 'Setup stopped'
    };

    function snapshot() {
      seq += 1;
      var steps = stepsFor(kind);
      var phase = { fresh: 'preparing', manifest: 'preparing', downloading: 'preparing', patching: 'preparing', libraries: 'preparing', assets: 'preparing', launching: 'launching', running: 'running', error: 'error', ready: 'ready' }[kind] || 'ready';
      var percent = phase === 'ready' || phase === 'running' || phase === 'launching' ? 1 : percentOf(steps);
      var hookDone = { patching: 7, libraries: 18, natives: 18, assets: 18, ready: 18, running: 18, launching: 18, error: 3 }[kind] || 0;
      var logs = LOGS.slice(0, kind === 'fresh' ? 1 : kind === 'manifest' ? 2 : kind === 'downloading' ? 2 : kind === 'patching' ? 4 : kind === 'error' ? 5 : LOGS.length);
      if (kind === 'error') logs.push('error: Patcher exited with 1');
      if (kind === 'running') logs.push('launching 1.20.1 as egop', 'game started (pid 18492)');
      return {
        seq: seq,
        phase: phase,
        steps: steps,
        percent: percent,
        activity: kind === 'running' ? ('Playing as ' + profile) : (ACTIVITY[kind] || 'Ready when you are'),
        error: kind === 'error' ? 'Patcher failed: method not found in fjt.a' : null,
        exitCode: null,
        config: JSON.parse(JSON.stringify(config)),
        profile: profile,
        playtimeSeconds: kind === 'running' ? 45247 : 45240,
        elyPatch: !!elyPatch,
        java: kind === 'fresh' ? null : JAVA,
        paths: PATHS,
        hooks: { done: hookDone, total: 18, label: kind === 'patching' ? 'shield: layer' : '' },
        logs: logs
      };
    }

    function push() { if (listener) listener({ payload: snapshot() }); }

    function setKind(k) { kind = k; push(); }

    function normalize(c) {
      var nick = String(c.username || '').trim() || 'Player';
      var xmx = Math.max(1024, Math.min(32768, Number(c.xmxMb) || 6144));
      var xms = Math.max(512, Math.min(xmx, Number(c.xmsMb) || 2048));
      [['width', 640, 7680], ['height', 480, 4320]].forEach(function (r) {
        if (!(Number(c[r[0]]) >= r[1] && Number(c[r[0]]) <= r[2])) throw 'Window size must be between 640×480 and 7680×4320.';
      });
      return {
        username: nick, xmsMb: Math.round(xms), xmxMb: Math.round(xmx),
        width: Math.round(Number(c.width)), height: Math.round(Number(c.height)),
        javaPath: String(c.javaPath || '').trim(), gameDir: String(c.gameDir || '').trim(),
        assetsDir: String(c.assetsDir || '').trim(), clientDir: String(c.clientDir || '').trim()
      };
    }
    function invoke(cmd, args) {
      return new Promise(function (resolve, reject) {
        window.setTimeout(function () {
          try {
            if (cmd === 'get_state') resolve(snapshot());
            else if (cmd === 'start_prepare') { kind = 'patching'; push(); resolve(null); }
            else if (cmd === 'play') { kind = 'running'; push(); resolve(null); }
            else if (cmd === 'save_config') {
              var next = normalize(args && args.cfg ? args.cfg : {});
              var changed = JSON.stringify(next) !== JSON.stringify(config);
              config = next;
              resolve(JSON.parse(JSON.stringify(config)));
              if (changed) { kind = 'patching'; push(); }
            } else if (cmd === 'download_ely_patch') {
              window.setTimeout(function () {
                elyPatch = true;
                push();
                resolve('Ely.by patch downloaded (preview)');
              }, 500);
            } else if (cmd === 'window_close') { toast('Window control: close (preview)'); resolve(null); }
            else if (cmd === 'window_minimize' || cmd === 'window_toggle_maximize' || cmd === 'window_drag') resolve(null);
            else resolve(null);
          } catch (e) { reject(e); }
        }, 40 + Math.floor(Math.random() * 60));
      });
    }

    var api = {
      invoke: invoke,
      listen: function (event, cb) { listener = cb; return Promise.resolve(function () {}); }
    };
    window.__mock = {
      afterBoot: function () {
        if (q.get('instant')) body.classList.add('instant');
        if (q.get('view') === 'settings') setView('settings');
        if (q.get('modal') === 'log') openModal();
        if (q.get('toast')) toast(q.get('toast'));
      },
      kind: function (k) { setKind(k); }
    };
    return api;
  })();

  var invoke = IS_TAURI ? TAURI.core.invoke : MOCK.invoke;
  var listen = IS_TAURI ? TAURI.event.listen : MOCK.listen;

  // ------------------------------------------------------------- snapshot
  var state = null;
  var lastSeq = -1;
  var prevPhase = null;

  function applySnapshot(s) {
    if (!s || typeof s.seq !== 'number') return;
    if (s.seq < lastSeq) return;
    lastSeq = s.seq;
    state = s;
    render(s);
    if (prevPhase === 'running' && s.phase === 'ready') {
      if (s.exitCode) toast('Game closed · exit code ' + s.exitCode, 'warn');
      else toast('Game closed');
    }
    prevPhase = s.phase;
  }

  var playMode = null, playLabel = null, playMeta = null;

  function renderSteps(steps) {
    for (var i = 0; i < steps.length; i++) {
      var s = steps[i];
      var ref = stepEls[s.id];
      if (!ref) continue;
      if (ref.status !== s.status) { ref.el.dataset.status = s.status; ref.status = s.status; }
      setText(ref.title, s.title || TITLES_FALLBACK[s.id] || '');
      var detail = s.detail || '';
      if (ref.detailText !== detail) {
        ref.detail.textContent = detail;
        ref.detail.title = detail;
        ref.detailText = detail;
      }
    }
  }

  function renderPlay(s) {
    var mode, label, meta = '';
    if (s.phase === 'preparing') { mode = 'preparing'; label = 'Preparing'; meta = Math.round((s.percent || 0) * 100) + '%'; }
    else if (s.phase === 'launching') { mode = 'launching'; label = 'Starting'; }
    else if (s.phase === 'running') { mode = 'running'; label = 'Playing'; meta = s.profile || s.config.username; }
    else if (s.phase === 'error') { mode = 'error'; label = 'Retry setup'; }
    else { mode = 'play'; label = 'Play'; }

    if (playMode !== mode) { playBtn.dataset.mode = mode; playMode = mode; }
    if (playLabel !== label) { playLabelEl.textContent = label; playLabel = label; }
    if (playMeta !== meta) { playMetaEl.textContent = meta; playMeta = meta; }
    var disabled = (mode === 'preparing' || mode === 'launching' || mode === 'running');
    setAttr(playBtn, 'aria-disabled', disabled ? 'true' : 'false');
    setAttr(playBtn, 'title', disabled ? '' : (mode === 'play' ? 'Launch kamasutra 1.20.1' : mode === 'error' ? 'Run setup again' : ''));
  }

  function fmtPlaytime(sec) {
    var total = Math.max(0, Math.floor(Number(sec) || 0));
    var minutes = Math.floor(total / 60);
    if (minutes < 1) return '<1m';
    var h = Math.floor(minutes / 60);
    var m = minutes % 60;
    if (h < 1) return m + 'm';
    return h + 'h ' + m + 'm';
  }

  function render(s) {
    body.dataset.phase = s.phase;
    setText(helloName, s.profile || s.config.username);
    setText(playtimeEl, fmtPlaytime(s.playtimeSeconds));

    var pct = Math.max(0, Math.min(1, s.percent || 0));
    var pctText = Math.round(pct * 100) + '%';
    var meta = s.phase === 'ready' ? 'Ready' : s.phase === 'running' ? 'Playing' : s.phase === 'error' ? 'Failed' : pctText;
    setText(overallPct, meta);
    var width = (pct * 100).toFixed(1) + '%';
    if (overallFill.style.width !== width) overallFill.style.width = width;
    setAttr(overallBar, 'aria-valuenow', String(Math.round(pct * 100)));

    renderSteps(s.steps || []);
    renderPlay(s);
    setText(activityEl, s.activity || '');

    var canVerify = (s.phase === 'ready' || s.phase === 'error');
    setAttr(btnVerify, 'aria-disabled', canVerify ? 'false' : 'true');

    renderLogs(s.logs || []);
    if (body.dataset.view === 'settings') renderFormHints(s);
  }

  var TITLES_FALLBACK = {
    runtime: 'Java runtime', manifest: 'Version manifest', client: 'Client jar', patch: 'Autopatch',
    libraries: 'Libraries', natives: 'Natives', assets: 'Assets'
  };

  // ------------------------------------------------------------------ log
  var modalOpen = false;
  var logStick = true;
  var logKey = '';

  function renderLogs(logs) {
    var key = logs.length + '|' + (logs[0] || '') + '|' + (logs[logs.length - 1] || '');
    if (key === logKey) return;
    logKey = key;
    var frag = document.createDocumentFragment();
    for (var i = 0; i < logs.length; i++) {
      var line = logs[i];
      var div = document.createElement('div');
      div.textContent = line;
      if (/(^|\s)(error|fatal|exception|failed)/i.test(line)) div.className = 'l-err';
      frag.appendChild(div);
    }
    logBody.replaceChildren(frag);
    if (modalOpen && logStick) logBody.scrollTop = logBody.scrollHeight;
    setText(logNote, logs.length ? (logs.length + ' lines · ' + (state ? state.paths.data : '')) : 'No log lines yet.');
  }

  function openModal() {
    modalOpen = true;
    logStick = true;
    body.classList.add('modal-open');
    logBody.scrollTop = logBody.scrollHeight;
    try { logBody.focus({ preventScroll: true }); } catch (e) { logBody.focus(); }
  }
  function closeModal() {
    if (!modalOpen) return;
    modalOpen = false;
    body.classList.remove('modal-open');
    try { logLink.focus({ preventScroll: true }); } catch (e) { logLink.focus(); }
  }

  logBody.addEventListener('scroll', function () {
    logStick = logBody.scrollTop + logBody.clientHeight >= logBody.scrollHeight - 24;
  });
  logLink.addEventListener('click', openModal);
  logClose.addEventListener('click', closeModal);
  scrim.addEventListener('click', closeModal);

  logCopy.addEventListener('click', function () {
    var text = state && state.logs ? state.logs.join('\r\n') : '';
    var done = function () { toast('Log copied'); };
    var fail = function () {
      try {
        var range = document.createRange();
        range.selectNodeContents(logBody);
        var sel = window.getSelection();
        sel.removeAllRanges();
        sel.addRange(range);
        done();
      } catch (e) { toast('Could not copy the log', 'warn'); }
    };
    if (navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(text).then(done, fail);
    } else fail();
  });

  // ------------------------------------------------------------- settings
  var DEFAULT_CFG = { username: 'Player', xmsMb: 2048, xmxMb: 6144, width: 1280, height: 720, javaPath: '', gameDir: '', assetsDir: '', clientDir: '' };
  var XMX_OPTS = [2048, 4096, 6144, 8192, 12288, 16384];
  var XMS_OPTS = [512, 1024, 2048, 4096];
  var PRESETS = [[1280, 720], [1600, 900], [1920, 1080], [2560, 1440]];

  var fXmx = 6144, fXms = 2048, fW = 1280, fH = 720;

  function segMemLabel(mb) { return (mb % 1024 === 0) ? (mb / 1024) + 'G' : mb + 'M'; }
  function fmtMem(mb) { return (mb % 1024 === 0) ? (mb / 1024) + ' GB' : (mb / 1024).toFixed(1) + ' GB'; }

  function makeSeg(group, value, label) {
    var b = document.createElement('button');
    b.type = 'button';
    b.className = 'seg';
    b.dataset.value = value;
    b.textContent = label;
    group.appendChild(b);
    return b;
  }

  function buildSegs() {
    XMX_OPTS.forEach(function (mb) { makeSeg(elXmx, String(mb), segMemLabel(mb)); });
    XMS_OPTS.forEach(function (mb) { makeSeg(elXms, String(mb), segMemLabel(mb)); });
    PRESETS.forEach(function (p) { makeSeg(elPresets, p[0] + 'x' + p[1], p[0] + ' × ' + p[1]); });

    elXmx.addEventListener('click', function (e) {
      var b = e.target.closest('.seg'); if (!b) return;
      pickXmx(parseInt(b.dataset.value, 10));
    });
    elXms.addEventListener('click', function (e) {
      var b = e.target.closest('.seg'); if (!b) return;
      pickXms(parseInt(b.dataset.value, 10));
    });
    elPresets.addEventListener('click', function (e) {
      var b = e.target.closest('.seg'); if (!b) return;
      var parts = b.dataset.value.split('x');
      pickPreset(parseInt(parts[0], 10), parseInt(parts[1], 10));
    });
  }

  /* Marks the matching segment; with allowTemp a value outside the preset
     list is shown as one more option so any config stays visible. */
  function setSeg(group, value, label, allowTemp) {
    allowTemp = allowTemp !== false;
    var found = null;
    $all('.seg', group).forEach(function (b) { if (b.dataset.value === String(value)) found = b; });
    if (!found && allowTemp) {
      $all('.seg', group).forEach(function (b) { if (b.dataset.temp) b.remove(); });
      found = makeSeg(group, String(value), label);
      found.dataset.temp = '1';
      // keep numeric groups ordered
      var items = $all('.seg', group);
      items.sort(function (a, b) { return parseFloat(a.dataset.value) - parseFloat(b.dataset.value); });
      items.forEach(function (b) { group.appendChild(b); });
    }
    $all('.seg', group).forEach(function (b) { b.classList.toggle('on', b === found); });
    if (found) group.dataset.value = String(value);
    return !!found;
  }

  function renderMemory() {
    setSeg(elXmx, fXmx, segMemLabel(fXmx));
    setSeg(elXms, fXms, segMemLabel(fXms));
    setText(xmxValue, fmtMem(fXmx));
    setText(xmsValue, fmtMem(fXms));
  }
  function pickXmx(v) { fXmx = v; if (fXms > fXmx) fXms = fXmx; renderMemory(); markDirty(); }
  function pickXms(v) { fXms = v; if (fXmx < fXms) fXmx = fXms; renderMemory(); markDirty(); }

  function renderSize() {
    setText(sizeValue, fW + ' × ' + fH);
    setSeg(elPresets, fW + 'x' + fH, '', false);
  }
  function pickPreset(w, h) {
    fW = w; fH = h;
    wInput.value = String(w);
    hInput.value = String(h);
    renderSize();
    markDirty();
  }
  function readSizeInputs() {
    var w = parseInt(wInput.value, 10), h = parseInt(hInput.value, 10);
    if (Number.isFinite(w) && w > 0) fW = w;
    if (Number.isFinite(h) && h > 0) fH = h;
    renderSize();
    markDirty();
  }
  wInput.addEventListener('input', readSizeInputs);
  hInput.addEventListener('input', readSizeInputs);
  wInput.addEventListener('blur', function () {
    fW = Math.max(640, Math.min(7680, Number.isFinite(fW) ? fW : 1280));
    wInput.value = String(fW); renderSize();
  });
  hInput.addEventListener('blur', function () {
    fH = Math.max(480, Math.min(4320, Number.isFinite(fH) ? fH : 720));
    hInput.value = String(fH); renderSize();
  });

  function clearError() {
    formError.classList.remove('show');
    setText(formError, '');
    $all('.input.invalid').forEach(function (el) { el.classList.remove('invalid'); });
  }
  function showError(text, field) {
    setText(formError, text);
    formError.classList.add('show');
    if (field) {
      field.classList.add('invalid');
      field.focus({ preventScroll: false });
      try { field.scrollIntoView({ block: 'nearest', behavior: 'smooth' }); } catch (e) { /* older engines */ }
    }
  }
  function markDirty() { /* the Apply button stays the single commit point */ }

  function setHint(el, text) {
    if (el.textContent !== text) el.textContent = text;
    if (el.title !== text) el.title = text;
  }
  function renderFormHints(s) {
    if (s.java) {
      setText(javaInfo, s.java.vendor + ' ' + s.java.version);
      setHint(javaHint, 'Detected at ' + s.java.path);
    } else {
      setText(javaInfo, 'Not found');
      setHint(javaHint, 'No Java 17+ runtime detected yet.');
    }
    setHint(clientHint, 'CEF jars are read from ' + s.paths.cef);
    setHint(assetsHint, 'Using ' + s.paths.assets);
    setHint(gameHint, 'Using ' + s.paths.game);
    if (authlibInfo) setText(authlibInfo, s.elyPatch ? 'Installed' : 'Not installed');
    if (authlibHint) {
      setHint(authlibHint, 'authlib-injector for ely.by accounts -> ' + s.paths.client + '\\libs\\authlib-injector.jar');
    }
  }

  function fillForm(cfg) {
    fXmx = cfg.xmxMb || 6144;
    fXms = cfg.xmsMb || 2048;
    fW = cfg.width || 1280;
    fH = cfg.height || 720;
    wInput.value = String(fW);
    hInput.value = String(fH);
    javaInput.value = cfg.javaPath || '';
    clientInput.value = cfg.clientDir || '';
    assetsInput.value = cfg.assetsDir || '';
    gameInput.value = cfg.gameDir || '';
    javaInput.placeholder = 'Auto-detect';
    clientInput.placeholder = 'kmstr-client folder';
    assetsInput.placeholder = 'Auto-detect, or download into launcher data';
    gameInput.placeholder = 'Launcher data\\game';
    renderMemory();
    renderSize();
    clearError();
    if (state) renderFormHints(state);
  }

  function readForm() {
    var w = parseInt(wInput.value, 10), h = parseInt(hInput.value, 10);
    return {
      // account selection lives in the client; keep the stored fallback as is
      username: state && state.config && state.config.username ? state.config.username : 'Player',
      xmsMb: Math.round(fXms),
      xmxMb: Math.round(fXmx),
      width: Number.isFinite(w) && w > 0 ? w : fW,
      height: Number.isFinite(h) && h > 0 ? h : fH,
      javaPath: javaInput.value.trim(),
      gameDir: gameInput.value.trim(),
      assetsDir: assetsInput.value.trim(),
      clientDir: clientInput.value.trim()
    };
  }

  function pickCfg(c) {
    return {
      username: c.username, xmsMb: c.xmsMb, xmxMb: c.xmxMb, width: c.width, height: c.height,
      javaPath: c.javaPath || '', gameDir: c.gameDir || '', assetsDir: c.assetsDir || '', clientDir: c.clientDir || ''
    };
  }

  function setView(view) {
    var v = view === 'settings' ? 'settings' : 'main';
    body.dataset.view = v;
    panel.dataset.view = v;
    setAttr(chip, 'aria-expanded', v === 'settings' ? 'true' : 'false');
    setAttr(panel, 'data-view', v);
    settingsView.setAttribute('aria-hidden', v === 'settings' ? 'false' : 'true');
    mainView.setAttribute('aria-hidden', v === 'main' ? 'false' : 'true');
    if (v === 'settings') {
      closeModal();
      if (state) fillForm(state.config);
      formScroll.scrollTop = 0;
    } else {
      clearError();
    }
  }

  chip.addEventListener('click', function () { setView(body.dataset.view === 'settings' ? 'main' : 'settings'); });
  settingsBack.addEventListener('click', function () { setView('main'); });
  settingsClose.addEventListener('click', function () { setView('main'); });
  settingsReset.addEventListener('click', function () {
    fillForm(DEFAULT_CFG);
    if (state) renderFormHints(state);
    formScroll.scrollTop = 0;
  });

  $all('input', settingsForm).forEach(function (inp) {
    inp.addEventListener('input', function () { inp.classList.remove('invalid'); });
  });

  var saving = false;
  settingsForm.addEventListener('submit', function (e) {
    e.preventDefault();
    if (saving) return;
    clearError();
    var cfg = readForm();
    if (!(cfg.width >= 640 && cfg.width <= 7680 && cfg.height >= 480 && cfg.height <= 4320)) {
      showError('Window size must be between 640×480 and 7680×4320.', wInput);
      return;
    }
    if (state && JSON.stringify(cfg) === JSON.stringify(pickCfg(state.config))) {
      setView('main');
      return;
    }
    saving = true;
    settingsApply.setAttribute('disabled', '');
    invoke('save_config', { cfg: cfg }).then(function (saved) {
      saving = false;
      settingsApply.removeAttribute('disabled');
      if (saved && state) {
        state.config = pickCfg(saved);
        setText(helloName, state.profile || state.config.username);
      }
      setView('main');
      toast('Settings saved');
    }, function (err) {
      saving = false;
      settingsApply.removeAttribute('disabled');
      showError(fmtErr(err), null);
    });
  });

  // -------------------------------------------------------------- actions
  playBtn.addEventListener('click', function () {
    if (!state) return;
    var ph = state.phase;
    if (ph === 'preparing' || ph === 'launching' || ph === 'running') return;
    if (ph === 'error') {
      invoke('start_prepare').catch(function (e) { toast(fmtErr(e), 'warn'); });
      return;
    }
    invoke('play').catch(function (e) { toast(fmtErr(e), 'warn'); });
  });

  btnVerify.addEventListener('click', function () {
    if (!state) return;
    if (state.phase !== 'ready' && state.phase !== 'error') return;
    setView('main');
    invoke('start_prepare').catch(function (e) { toast(fmtErr(e), 'warn'); });
  });

  btnFolder.addEventListener('click', function () {
    invoke('open_game_folder').then(function () { toast('Game folder opened'); }, function (e) { toast(fmtErr(e), 'warn'); });
  });

  if (authlibBtn) {
    authlibBtn.addEventListener('click', function () {
      if (authlibBusy) return;
      authlibBusy = true;
      authlibBtn.setAttribute('disabled', '');
      authlibBtn.textContent = 'Downloading…';
      invoke('download_ely_patch').then(function (msg) {
        authlibBusy = false;
        authlibBtn.removeAttribute('disabled');
        authlibBtn.textContent = 'Download Ely.by patch';
        toast(typeof msg === 'string' && msg ? msg : 'Ely.by patch downloaded');
        if (state) {
          state.elyPatch = true;
          renderFormHints(state);
        }
      }, function (e) {
        authlibBusy = false;
        authlibBtn.removeAttribute('disabled');
        authlibBtn.textContent = 'Download Ely.by patch';
        toast(fmtErr(e), 'warn');
      });
    });
  }

  $all('.wc').forEach(function (btn) {
    btn.addEventListener('click', function () {
      var act = btn.dataset.act;
      if (!IS_TAURI) { toast('Window: ' + act + ' (preview)'); return; }
      var cmd = act === 'min' ? 'window_minimize' : act === 'max' ? 'window_toggle_maximize' : 'window_close';
      invoke(cmd).catch(function () {});
    });
  });

  bar.addEventListener('mousedown', function (e) {
    if (e.button !== 0 || e.target.closest('button')) return;
    if (!IS_TAURI) return;
    invoke('window_drag').catch(function () {});
  });
  bar.addEventListener('dblclick', function (e) {
    if (e.target.closest('button')) return;
    if (IS_TAURI) invoke('window_toggle_maximize').catch(function () {});
  });

  window.addEventListener('keydown', function (e) {
    if (e.key !== 'Escape') return;
    if (modalOpen) closeModal();
    else if (body.dataset.view === 'settings') setView('main');
  });

  // ------------------------------------------------------------------ fit
  function fit() {
    var s = Math.min(window.innerWidth / 960, window.innerHeight / 600);
    document.documentElement.style.setProperty('--s', String(Math.max(0.4, s)));
  }
  window.addEventListener('resize', fit);

  // ----------------------------------------------------------------- boot
  function boot() {
    fit();
    buildSegs();
    if (!IS_TAURI) {
      var q = new URLSearchParams(location.search);
      if (!q.get('mock')) body.dataset.phase = 'ready';
    }
    listen('state', function (ev) { applySnapshot(ev.payload); }).then(function () {
      return invoke('get_state');
    }).then(function (snap) {
      applySnapshot(snap);
      if (!IS_TAURI && window.__mock) window.__mock.afterBoot();
    }).catch(function (e) {
      toast(fmtErr(e), 'warn');
    });
  }

  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', boot);
  else boot();
})();
