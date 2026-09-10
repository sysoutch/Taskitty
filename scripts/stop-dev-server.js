/** Stops the browser dev server (`cargo run -p server --bin server`, 127.0.0.1:3000). */
const { execSync } = require("node:child_process");
const net = require("node:net");

const PORT = 3000;
const IS_WIN = process.platform === "win32";

function portOpen() {
    return new Promise((resolve) => {
        let settled = false;
        const socket = net.connect({ host: "127.0.0.1", port: PORT });
        const finish = (value) => { if (!settled) { settled = true; try { socket.destroy(); } catch {} resolve(value); } };
        socket.once("connect", () => finish(true));
        socket.once("error", () => finish(false));
        const timer = setTimeout(() => finish(false), 1000);
        if (timer.unref) timer.unref();
    });
}

function pidsListeningOnPort() {
    // Works for servers started by hand, via `npm run dev:browser`, or any other way.
    const pids = new Set();
    try {
        if (IS_WIN) {
            const out = execSync(`netstat -ano | findstr :${PORT}`, { encoding: "utf8" });
            for (const line of out.split(/\r?\n/)) {
                if (!/LISTENING/i.test(line)) continue;
                // netstat columns: Proto  LocalAddress  ForeignAddress  State  PID
                const parts = line.trim().split(/\s+/);
                // endsWith keeps :3000 from matching e.g. :30001 in the findstr output.
                if (parts.length >= 5 && parts[1].endsWith(`:${PORT}`)) {
                    const pid = Number(parts[4]);
                    if (pid) pids.add(pid);
                }
            }
        } else {
            let out = "";
            try {
                out = execSync(`lsof -ti tcp:${PORT} -sTCP:LISTEN`, { encoding: "utf8" });
            } catch { /* no listener or lsof missing */ }
            for (const line of out.split(/\r?\n/)) {
                const pid = Number(line.trim());
                if (pid) pids.add(pid);
            }
        }
    } catch { /* netstat unavailable */ }
    return [...pids];
}

function killTree(pid) {
    try {
        if (IS_WIN) {
            execSync(`taskkill /PID ${pid} /T /F`, { stdio: "ignore" });
        } else {
            try { process.kill(-pid, "SIGTERM"); } catch { try { process.kill(pid, "SIGTERM"); } catch { /* gone */ } }
        }
    } catch { /* already gone */ }
}

function waitForPortClosed(timeoutMs) {
    const started = Date.now();
    return new Promise((resolve) => {
        (async () => {
            for (;;) {
                if (!(await portOpen())) return resolve(true);
                if (Date.now() - started > timeoutMs) return resolve(false);
                await new Promise((r) => setTimeout(r, 500));
            }
        })();
    });
}

(async () => {
    if (!(await portOpen())) {
        console.log(`No dev server is listening on port ${PORT}.`);
        return;
    }
    const pids = pidsListeningOnPort();
    if (pids.length === 0) {
        console.error(`Something is listening on port ${PORT} but no PID was found. Stop it manually.`);
        process.exit(1);
    }
    for (const pid of pids) killTree(pid);
    console.log(`Killed dev server PID${pids.length > 1 ? "s" : ""}: ${pids.join(", ")}`);
    if (!(await waitForPortClosed(15_000))) {
        for (const pid of pids) killTree(pid); // escalate once (Unix SIGTERM may be swallowed).
        if (!(await waitForPortClosed(10_000))) {
            console.error(`Could not stop the dev server on port ${PORT}. PID was ${pids.join(", ")}.`);
            process.exit(1);
        }
    }
    console.log("Dev server stopped.");
})();
