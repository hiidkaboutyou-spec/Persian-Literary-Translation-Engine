import { spawn } from "node:child_process";
import { StringDecoder } from "node:string_decoder";

export function launchChrome(executable, profile) {
  const child = spawn(executable, [
    "--remote-debugging-pipe", "--no-first-run", "--disable-background-networking",
    "--disable-component-update", "--disable-dev-shm-usage",
    "--host-resolver-rules=MAP * ~NOTFOUND", "--user-data-dir=" + profile,
  ], { stdio: ["ignore", "ignore", "ignore", "pipe", "pipe"] });
  const pending = new Map();
  const events = new Map();
  const decoder = new StringDecoder("utf8");
  let ready = true;
  let id = 0;
  let buffer = "";

  function finish() {
    ready = false;
    for (const call of pending.values()) {
      clearTimeout(call.timer);
      call.reject(new Error("Chromium DevTools pipe closed"));
    }
    pending.clear();
  }

  child.on("error", finish);
  child.on("exit", finish);
  child.stdio[3].on("error", finish);
  child.stdio[4].on("data", chunk => {
    buffer += decoder.write(chunk);
    let end;
    while ((end = buffer.indexOf("\0")) >= 0) {
      let packet;
      try {
        packet = JSON.parse(buffer.slice(0, end));
      } catch {
        finish();
        child.kill();
        return;
      }
      buffer = buffer.slice(end + 1);
      if (packet.id) {
        const call = pending.get(packet.id);
        if (!call) continue;
        pending.delete(packet.id);
        clearTimeout(call.timer);
        if (packet.error) call.reject(new Error("Chromium rejected " + call.method));
        else call.resolve(packet.result);
      } else {
        for (const receive of events.get(packet.method) ?? []) receive(packet.params);
      }
    }
  });

  function send(method, params = {}, sessionId) {
    if (!ready) return Promise.reject(new Error("Chromium DevTools pipe is not running"));
    return new Promise((resolve, reject) => {
      const current = ++id;
      const timer = setTimeout(() => {
        pending.delete(current);
        reject(new Error("Chromium timed out during " + method));
      }, 12000);
      pending.set(current, {resolve, reject, timer, method});
      child.stdio[3].write(JSON.stringify({id: current, method, params, sessionId}) + "\0");
    });
  }

  return {
    send,
    on(method, receive) {
      if (!events.has(method)) events.set(method, []);
      events.get(method).push(receive);
    },
    close() {
      finish();
      child.kill();
    },
  };
}
