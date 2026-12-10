// Loads contents/ui/lib.js (a QML ".pragma library" script) in node.
// ".pragma library" is not valid JavaScript, so the directive line is removed
// before evaluation; everything else is the unmodified file.
import { readFileSync } from "node:fs"
import { fileURLToPath } from "node:url"
import path from "node:path"

export const uiDir = path.join(path.dirname(fileURLToPath(import.meta.url)), "..", "package", "contents", "ui")

export function loadLib() {
    const src = readFileSync(path.join(uiDir, "lib.js"), "utf8")
    if (!/^\.pragma library\s*$/m.test(src)) throw new Error("lib.js must start with .pragma library")
    const body = src.replace(/^\.pragma library\s*$/m, "")
    const module = { exports: {} }
    new Function("module", body)(module)
    return module.exports
}
