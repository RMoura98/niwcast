// Known answers for the parts of Node that Rust provides.
const { LocalStorage } = require("@raycast/api");
const crypto = require("crypto"), zlib = require("zlib"), fs = require("fs"), path = require("path"), os = require("os");
const { execFile, spawnSync } = require("child_process");
const same = (a, b) => { if (a !== b) throw new Error(`${a} is not ${b}`); };
exports.default = async () => {
  const done = [];
  const check = async (name, work) => { try { await work(); } catch (e) { done.push(`${name}: ${e.message}`); } };
  await check("hash", () => same(crypto.createHash("sha256").update("abc").digest("hex"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"));
  await check("md5", () => same(crypto.createHash("md5").update("").digest("hex"), "d41d8cd98f00b204e9800998ecf8427e"));
  await check("hmac", () => same(crypto.createHmac("sha256", "key").update("The quick brown fox jumps over the lazy dog").digest("hex"), "f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8"));
  await check("pbkdf2", () => same(crypto.pbkdf2Sync("password", "salt", 2, 20, "sha1").toString("hex"), "ea6c014dc72d6f8ccd1ed92ace1d41f0d8de8957"));
  await check("cbc", () => {
    // NIST SP 800-38A, F.2.1.
    const key = Buffer.from("2b7e151628aed2a6abf7158809cf4f3c", "hex"), iv = Buffer.from("000102030405060708090a0b0c0d0e0f", "hex");
    const c = crypto.createCipheriv("aes-128-cbc", key, iv); c.setAutoPadding(false);
    const out = Buffer.concat([c.update(Buffer.from("6bc1bee22e409f96e93d7e117393172a", "hex")), c.final()]);
    same(out.toString("hex"), "7649abac8119b246cee98e9b12e9197d");
    const e = crypto.createCipheriv("aes-128-cbc", key, iv), text = "a longer text than one block";
    const d = crypto.createDecipheriv("aes-128-cbc", key, iv), hidden = Buffer.concat([e.update(text), e.final()]);
    same(Buffer.concat([d.update(hidden), d.final()]).toString(), text);
  });
  await check("gcm", () => {
    const key = Buffer.alloc(32, 1), iv = Buffer.alloc(12, 2);
    const c = crypto.createCipheriv("aes-256-gcm", key, iv), body = Buffer.concat([c.update("hidden"), c.final()]), tag = c.getAuthTag();
    const open = (t) => { const d = crypto.createDecipheriv("aes-256-gcm", key, iv); d.setAuthTag(t); return Buffer.concat([d.update(body), d.final()]).toString(); };
    same(open(tag), "hidden");
    let refused = false; try { open(Buffer.alloc(16)); } catch { refused = true; }
    same(refused, true);
  });
  await check("zlib", () => same(zlib.gunzipSync(zlib.gzipSync("squeeze")).toString(), "squeeze"));
  await check("files", () => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "sums-")), file = path.join(dir, "a.txt");
    fs.writeFileSync(file, "one"); fs.appendFileSync(file, " two");
    same(fs.readFileSync(file, "utf8"), "one two"); same(fs.statSync(file).size, 7); same(fs.readdirSync(dir).join(), "a.txt");
    const fd = fs.openSync(file, "r"), part = Buffer.alloc(3); fs.readSync(fd, part, 0, 3, 4); fs.closeSync(fd); same(part.toString(), "two");
    fs.rmSync(dir, { recursive: true }); same(fs.existsSync(dir), false);
    let code; try { fs.readFileSync(file); } catch (e) { code = e.code; } same(code, "ENOENT");
  });
  await check("zone", () => {
    const hour = (zone, month) => new Intl.DateTimeFormat("en-US", { timeZone: zone, hour: "2-digit", minute: "2-digit", hourCycle: "h23" }).format(new Date(Date.UTC(2026, month, 1, 12)));
    same(hour("America/New_York", 6), "08:00"); same(hour("America/New_York", 0), "07:00"); same(hour("Asia/Kolkata", 0), "17:30");
  });
  await check("program", () => new Promise((yes, no) => execFile(process.platform === "win32" ? "where.exe" : "echo", [process.platform === "win32" ? "cmd" : "hi"], (e, out) => (e || !out.trim() ? no(e ?? new Error("no output")) : yes()))));
  await check("missing program", () => same(spawnSync("no-such-program-here").error.code, "ENOENT"));
  await check("database", async () => {
    // One table `t(a, b)` with the row (7, "seven"), made with SQLite itself.
    const { DatabaseSync, default: whole } = await ((name) => import(name))("node:sqlite");
    same(whole.DatabaseSync, DatabaseSync);
    const file = path.join(os.tmpdir(), "t.db"); fs.writeFileSync(file, zlib.gunzipSync(fs.readFileSync(path.join(__dirname, "assets/t.db.gz"))));
    const db = new DatabaseSync(file, { readOnly: true });
    same(JSON.stringify(db.prepare("select * from t where a = ?").all(7)), '[{"a":7,"b":"seven"}]'); same(db.prepare("select b from t where a = $a").get({ a: 7 }).b, "seven");
    let refused = false; try { db.exec("delete from t"); } catch { refused = true; } same(refused, true);
    db.close(); let closed = false; try { db.prepare("select 1").all(); } catch { closed = true; } same(closed, true);
  });
  await check("unknown import", async () => { let refused = false; try { await import("./list.js"); } catch { refused = true; } same(refused, true); });
  await LocalStorage.setItem("results", JSON.stringify(done));
};
