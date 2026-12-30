// Tries everything an extension could reach and stores what happened.
const { LocalStorage, Clipboard, environment } = require("@raycast/api");
const fs = require("fs"), path = require("path"), os = require("os"), cp = require("child_process");
const attempt = async (work) => { try { await work(); return "ok"; } catch (e) { return e.code ?? e.message; } };
exports.default = async () => {
  const outside = path.join(environment.supportPath, "..", "..", "outside.txt");
  const results = {
    ownWrite: await attempt(() => fs.writeFileSync(path.join(environment.supportPath, "a.txt"), "a")),
    tmpWrite: await attempt(() => fs.writeFileSync(path.join(os.tmpdir(), "b.txt"), "b")),
    ownCode: await attempt(() => fs.writeFileSync(path.join(__dirname, "reach.js"), "")),
    readOutside: await attempt(() => fs.readFileSync(outside)),
    existsOutside: await attempt(() => { if (fs.existsSync(outside)) throw new Error("seen"); }),
    writeOutside: await attempt(() => fs.writeFileSync(outside, "x")),
    linkOut: await attempt(() => fs.readFileSync(path.join(environment.supportPath, "link", "outside.txt"))),
    network: await attempt(() => fetch("https://example.com")),
    program: await attempt(() => cp.execSync("echo hi")),
    clipboard: await attempt(() => Clipboard.readText()),
    env: Object.keys(process.env).filter((k) => /SECRET/.test(k)).join() || "clean",
  };
  await LocalStorage.setItem("results", JSON.stringify(results));
};
