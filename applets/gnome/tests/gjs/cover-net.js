// OPTIONAL manual check (needs network; not run by build.sh):
//   gjs -m tests/gjs/cover-net.js https://example.com/some-cover.jpg
import GLib from 'gi://GLib';
import System from 'system';
import {CoverLoader} from '../../cover.js';

const url = ARGV[0];
const loader = new CoverLoader();
let done = false;
loader.fetch(url, (u, icon) => {
    print(`loaded ${u}: ${icon.bytes.get_size()} bytes, cached=${loader.cached(u) !== null}`);
    done = true;
});
const end = GLib.get_monotonic_time() + 15_000_000;
await new Promise(resolve => GLib.timeout_add(GLib.PRIORITY_DEFAULT, 100, () => {
    if (done || GLib.get_monotonic_time() > end) {
        resolve();
        return GLib.SOURCE_REMOVE;
    }
    return GLib.SOURCE_CONTINUE;
}));
print(done ? 'OK' : 'NOT LOADED (failed, rejected or timed out)');
loader.destroy();
System.exit(done ? 0 : 1);
