// Test-only loader hooks: resolve `gi://*` and `resource://*` imports to the
// in-memory fakes of world.mjs so extension.js can be loaded and driven by node.
// These fakes only model the *shape* of the GNOME Shell API that extension.js uses
// (and track timers/signal handlers to detect leaks). They prove nothing about
// real Shell behaviour.
import {registerHooks} from 'node:module';
import * as world from './world.mjs';

const worldUrl = new URL('./world.mjs', import.meta.url).href;

function sourceFor(spec) {
    if (spec.startsWith('gi://')) {
        const name = spec.slice('gi://'.length).split('?')[0];
        return `import {gi} from '${worldUrl}'; export default gi['${name}'];`;
    }
    const mod = world.modules[spec];
    if (!mod)
        throw new Error(`no stub for ${spec}`);
    const names = Object.keys(mod);
    return `import {modules} from '${worldUrl}'; const m = modules['${spec}'];\n` +
        names.map(n => `export const ${n} = m['${n}'];`).join('\n');
}

registerHooks({
    resolve(specifier, context, next) {
        if (specifier.startsWith('gi://') || specifier.startsWith('resource://'))
            return {url: `stub:${specifier}`, shortCircuit: true};
        return next(specifier, context);
    },
    load(url, context, next) {
        if (url.startsWith('stub:'))
            return {format: 'module', source: sourceFor(url.slice('stub:'.length)), shortCircuit: true};
        return next(url, context);
    },
});
