import { readFile, realpath, stat } from "node:fs/promises";

export async function localFile(path, maxBytes) {
  const absolute = await realpath(path);
  const info = await stat(absolute);
  if (!info.isFile() || info.size === 0 || info.size > maxBytes) {
    throw new Error("local file missing or outside the diagnostic size bound");
  }
  return absolute;
}

export async function assertNoEgress() {
  const [devices, routing] = await Promise.all([
    readFile("/proc/net/dev", "utf8"), readFile("/proc/net/route", "utf8"),
  ]);
  const interfaces = [...devices.matchAll(/^\s*([^: \n]+):/gm)].map(x => x[1]);
  if (interfaces.length !== 1 || interfaces[0] !== "lo" || routing.trim().split("\n").length > 1) {
    throw new Error("the diagnostic must run in an isolated Linux network namespace");
  }
}
