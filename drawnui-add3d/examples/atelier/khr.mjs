import fs from 'node:fs';
import assert from 'node:assert/strict';
import {MeshoptEncoder as E, MeshoptDecoder as D} from 'meshoptimizer';
await Promise.all([E.ready, D.ready]);
const root = new URL('./', import.meta.url);
const read = name => fs.readFileSync(new URL(name, root));
const doc = JSON.parse(read('packed.gltf'));
const src = read('strap.bin'), old = read('packed.bin');
const ext = 'EXT_meshopt_compression', khr = 'KHR_meshopt_compression';
let buf = Buffer.alloc(0);
for (const v of doc.bufferViews) {
    const e = v.extensions?.[ext];
    let bytes;
    if (e) {
        const data = src.subarray(v.byteOffset, v.byteOffset + v.byteLength);
        const {count, byteStride: stride, mode} = e;
        bytes = E.encodeGltfBuffer(data, count, stride, mode, 1);
        const out = Buffer.alloc(data.length);
        D.decodeGltfBuffer(out, count, stride, bytes, mode);
        if (mode === 'ATTRIBUTES') {
            assert.equal(bytes[0], 0xa1);
            assert.deepEqual(out, data);
        } else {
            const a = new Uint16Array(data.buffer, data.byteOffset, count);
            const b = new Uint16Array(out.buffer, out.byteOffset, count);
            for(let i=0; i<count; i+=3)
                assert.ok([0,1,2].some(r=>[0,1,2].every(j=>a[i+(j+r)%3]===b[i+j])));
        }
        e.byteOffset = buf.length;
        e.byteLength = bytes.length;
    } else {
        bytes = old.subarray(v.byteOffset, v.byteOffset + v.byteLength);
        v.byteOffset = buf.length;
    }
    buf = Buffer.concat([buf, bytes, Buffer.alloc((4 - bytes.length%4)%4)]);
}
doc.buffers[0].byteLength = buf.length;
doc.buffers[0].uri = 'khr.bin';
fs.writeFileSync(new URL('khr.gltf', root), JSON.stringify(doc,null,2).replaceAll(ext,khr));
fs.writeFileSync(new URL('khr.bin', root), buf);
console.log(src.length, old.length, buf.length);

