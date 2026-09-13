// One-shot CDP liveness probe with hard timeout.
(async () => {
    const t = (await (await fetch("http://127.0.0.1:9222/json")).json()).find((x) => x.type === "page");
    console.log("target:", t.url);
    const ws = new WebSocket(t.webSocketDebuggerUrl);
    const timer = setTimeout(() => { console.log("TIMEOUT - page not responding"); process.exit(2); }, 8000);
    ws.onopen = () => ws.send(JSON.stringify({ id: 1, method: "Runtime.evaluate", params: { expression: 'document.title + " | readyState=" + document.readyState', returnByValue: true } }));
    ws.onmessage = (e) => { const m = JSON.parse(e.data); if (m.id === 1) { clearTimeout(timer); console.log("RESPONSE:", JSON.stringify(m.result || m.error)); process.exit(0); } };
    ws.onerror = () => { console.log("WS ERROR"); process.exit(3); };
})();
