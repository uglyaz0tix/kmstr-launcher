// WebView2 DevTools helper (requires WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=<port>).
//   node scripts/cdp.js <port> eval "<expression>"
//   node scripts/cdp.js <port> shot <out.png>
//   node scripts/cdp.js <port> targets
const fs = require('fs');

async function main() {
  const [, , port, cmd, ...rest] = process.argv;
  if (!port || !cmd) { console.error('usage: cdp.js <port> eval|shot|targets ...'); process.exit(2); }
  const list = await (await fetch('http://127.0.0.1:' + port + '/json')).json();
  if (cmd === 'targets') { console.log(JSON.stringify(list, null, 2)); return; }
  const page = list.find((t) => t.type === 'page') || list[0];
  const ws = new WebSocket(page.webSocketDebuggerUrl);
  let id = 0;
  const pending = new Map();
  ws.onmessage = (ev) => {
    const m = JSON.parse(ev.data);
    if (m.id && pending.has(m.id)) { pending.get(m.id)(m); pending.delete(m.id); }
  };
  await new Promise((res, rej) => { ws.onopen = res; ws.onerror = rej; });
  const send = (method, params = {}) => new Promise((res) => { const i = ++id; pending.set(i, res); ws.send(JSON.stringify({ id: i, method, params })); });

  if (cmd === 'eval') {
    const r = await send('Runtime.evaluate', { expression: rest.join(' '), awaitPromise: true, returnByValue: true });
    const res = r.result || {};
    if (res.exceptionDetails) {
      console.error('EXCEPTION', JSON.stringify(res.exceptionDetails.exception || res.exceptionDetails, null, 2));
      process.exitCode = 1;
    } else if (res.result && 'value' in res.result) {
      const v = res.result.value;
      console.log(typeof v === 'string' ? v : JSON.stringify(v, null, 2));
    } else {
      console.log(JSON.stringify(r, null, 2));
    }
  } else if (cmd === 'shot') {
    const r = await send('Page.captureScreenshot', { format: 'png' });
    fs.writeFileSync(rest[0], Buffer.from(r.result.data, 'base64'));
    console.log('saved', rest[0]);
  } else if (cmd === 'click') {
    // click by selector or x,y
    const sel = rest[0];
    const expr = `(function(){var el=document.querySelector(${JSON.stringify(sel)}); if(!el) return 'missing'; var r=el.getBoundingClientRect(); return JSON.stringify({x:Math.round(r.left+r.width/2), y:Math.round(r.top+r.height/2)});})()`;
    const r = await send('Runtime.evaluate', { expression: expr, returnByValue: true });
    const pos = JSON.parse(r.result.result.value);
    for (const type of ['mouseMoved', 'mousePressed', 'mouseReleased']) {
      await send('Input.dispatchMouseEvent', { type, x: pos.x, y: pos.y, button: 'left', clickCount: 1 });
    }
    console.log('clicked', sel, pos);
  }
  ws.close();
}

main().catch((e) => { console.error(e && e.message ? e.message : e); process.exit(1); });
