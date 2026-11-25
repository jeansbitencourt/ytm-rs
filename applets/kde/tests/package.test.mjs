// Static checks of the Plasma package (no QML engine available): metadata,
// brace balance, import whitelist, lib.js usage, i18n catalog coverage.
import test from "node:test"
import assert from "node:assert/strict"
import { readFileSync, readdirSync, existsSync } from "node:fs"
import path from "node:path"
import { fileURLToPath } from "node:url"
import { loadLib, uiDir } from "./load-lib.mjs"

const root = path.join(path.dirname(fileURLToPath(import.meta.url)), "..")
const pkg = path.join(root, "package")
const contents = path.join(pkg, "contents")

function walk(dir) {
    return readdirSync(dir, { withFileTypes: true }).flatMap(e =>
        e.isDirectory() ? walk(path.join(dir, e.name)) : [path.join(dir, e.name)])
}
const qmlFiles = walk(contents).filter(f => f.endsWith(".qml"))

// Remove comments and string literals so braces inside them are ignored.
function stripCode(src) {
    let out = "", i = 0
    while (i < src.length) {
        const c = src[i], n = src[i + 1]
        if (c === "/" && n === "/") { while (i < src.length && src[i] !== "\n") i++; continue }
        if (c === "/" && n === "*") { i += 2; while (i < src.length && !(src[i] === "*" && src[i + 1] === "/")) i++; i += 2; continue }
        if (c === '"' || c === "'") {
            i++
            while (i < src.length && src[i] !== c) { if (src[i] === "\\") i++; i++ }
            i++; out += '""'; continue
        }
        out += c; i++
    }
    return out
}

test("metadata.json", () => {
    const m = JSON.parse(readFileSync(path.join(pkg, "metadata.json"), "utf8"))
    assert.equal(m.KPlugin.Id, "io.github.jeansbitencourt.ytmrs")
    assert.equal(m.KPackageStructure, "Plasma/Applet")
    assert.match(m["X-Plasma-API-Minimum-Version"], /^6\./)
    assert.ok(m.KPlugin.Name && m.KPlugin["Name[pt_BR]"] && m.KPlugin["Description[pt_BR]"])
    assert.ok(!("ServiceTypes" in m) && !("X-Plasma-API" in m), "Plasma 5 keys must not be used")
})

test("QML braces/brackets/parens balance", () => {
    for (const f of qmlFiles) {
        const code = stripCode(readFileSync(f, "utf8"))
        for (const [o, c] of [["{", "}"], ["[", "]"], ["(", ")"]]) {
            const open = code.split(o).length - 1, close = code.split(c).length - 1
            assert.equal(open, close, `${path.basename(f)}: ${o}${c} ${open} vs ${close}`)
        }
    }
})

test("QML imports are whitelisted (no Quickshell / qs.*)", () => {
    const allowed = new Set([
        "QtQuick", "QtQuick.Layouts", "QtQuick.Controls",
        "org.kde.plasma.plasmoid", "org.kde.plasma.core", "org.kde.plasma.components",
        "org.kde.plasma.plasma5support", "org.kde.plasma.configuration",
        "org.kde.kirigami", "org.kde.kcmutils",
    ])
    for (const f of qmlFiles) {
        for (const line of readFileSync(f, "utf8").split("\n")) {
            const m = /^import\s+([\w.]+)(?:\s+[\d.]+)?(?:\s+as\s+\w+)?\s*$/.exec(line)
            if (m) assert.ok(allowed.has(m[1]), `${path.basename(f)}: unexpected import ${m[1]}`)
            else if (/^import\s+"/.test(line)) assert.match(line, /^import "lib\.js" as Lib\s*$/)
            else assert.ok(!/^import\b/.test(line), `${path.basename(f)}: unparsed import: ${line}`)
        }
    }
})

test("every Lib.<fn> used by QML exists in lib.js", () => {
    const L = loadLib()
    for (const f of qmlFiles) {
        for (const m of readFileSync(f, "utf8").matchAll(/\bLib\.(\w+)/g))
            assert.ok(m[1] in L, `${path.basename(f)} uses missing Lib.${m[1]}`)
    }
})

test("no shell concatenation of metadata and no string-building of commands in QML", () => {
    for (const f of qmlFiles) {
        const src = readFileSync(f, "utf8")
        assert.ok(!/(?<!dis)connectSource\s*\(\s*[^)]*\+/.test(src), `${path.basename(f)}: connectSource with concatenation`)
        assert.ok(!/\beval\s*\(|Qt\.openUrlExternally|Qt\.createQmlObject|textFormat:\s*Text\.(Rich|Markdown|StyledText|AutoText)/.test(src),
            `${path.basename(f)}: forbidden construct`)
    }
    // executable engine only gets commands produced by Lib.buildCommand
    const main = readFileSync(path.join(uiDir, "main.qml"), "utf8")
    const connects = [...main.matchAll(/(?<!dis)connectSource\(([^)]*)\)/g)].map(m => m[1].trim()).filter(x => x)
    assert.deepEqual(connects.sort(), ["cmd", "cmd"])
    assert.ok(/var cmd = (Lib\.buildCommand|statusCommand)\(/.test(main))
})

test("metadata text elements render as plain text", () => {
    const full = readFileSync(path.join(uiDir, "FullRepresentation.qml"), "utf8")
    const labels = [...full.matchAll(/(PlasmaComponents3\.Label|Kirigami\.Heading)\s*\{([^}]*)\}/g)]
    assert.ok(labels.length >= 5)
    for (const l of labels) assert.match(l[2], /textFormat:\s*Text\.PlainText/)
    assert.match(full, /asynchronous:\s*true/)
    assert.match(full, /cache:\s*true/)
})

function poMsgids(file) {
    const text = readFileSync(file, "utf8")
    const ids = new Set()
    for (const m of text.matchAll(/^msgid "(.*)"$/gm)) if (m[1] !== "") ids.add(m[1].replace(/\\"/g, '"'))
    return ids
}

test("i18n: every msgid used in QML is in the .pot and translated in pt_BR.po", () => {
    const used = new Set()
    for (const f of qmlFiles)
        for (const m of readFileSync(f, "utf8").matchAll(/\bi18n\(\s*"((?:[^"\\]|\\.)*)"/g)) used.add(m[1].replace(/\\"/g, '"'))
    assert.ok(used.size > 20)
    const pot = poMsgids(path.join(root, "po", "plasma_applet_io.github.jeansbitencourt.ytmrs.pot"))
    const pt = poMsgids(path.join(root, "po", "pt_BR.po"))
    for (const id of used) {
        assert.ok(pot.has(id), `missing in .pot: ${id}`)
        assert.ok(pt.has(id), `missing in pt_BR.po: ${id}`)
    }
    for (const id of pt) assert.ok(used.has(id), `stale msgid in pt_BR.po: ${id}`)
    // placeholders must match between source and translation
    const text = readFileSync(path.join(root, "po", "pt_BR.po"), "utf8")
    for (const m of text.matchAll(/^msgid "(.*)"\nmsgstr "(.*)"$/gm)) {
        if (!m[1]) continue
        const ph = s => (s.match(/%\d/g) || []).sort().join()
        assert.equal(ph(m[1]), ph(m[2]), m[1])
        assert.notEqual(m[2], "", `empty translation: ${m[1]}`)
    }
})

test("config keys used by QML are declared in main.xml", () => {
    const xml = readFileSync(path.join(contents, "config", "main.xml"), "utf8")
    const declared = new Set([...xml.matchAll(/<entry name="(\w+)"/g)].map(m => m[1]))
    for (const f of qmlFiles) {
        const src = readFileSync(f, "utf8")
        for (const m of src.matchAll(/Plasmoid\.configuration\.(\w+)/g)) assert.ok(declared.has(m[1]), m[1])
        for (const m of src.matchAll(/\bcfg_(\w+)/g)) assert.ok(declared.has(m[1]), m[1])
    }
    assert.ok(existsSync(path.join(contents, "config", "config.qml")))
})
