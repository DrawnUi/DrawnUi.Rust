import {chromium} from 'playwright-core'
import {readFileSync, writeFileSync, mkdirSync} from 'node:fs'
import {resolve} from 'node:path'

// Use production assets from disk. Browser still paces presentation.
// Only simulation clock advances by fixed steps to keep traffic positions identical.
function instrument() {
  Object.assign(window, {tick:0, limit:24, costs:[], pairs:[], gpuTimes:[]})
  let gl, ext, current, pending=[]
  window.gpuStart=()=>{
    if (!gl) {
      gl=document.querySelector('canvas').getContext('webgl2')
      ext=gl.getExtension('EXT_disjoint_timer_query_webgl2')
    }
    if (!ext) return
    if (gl.getParameter(ext.GPU_DISJOINT_EXT)) {
      for (const [,query] of pending) gl.deleteQuery(query)
      pending=[]
      gpuTimes.length=0
    }
    while (pending.length && gl.getQueryParameter(pending[0][1],gl.QUERY_RESULT_AVAILABLE)) {
      const [i,query]=pending.shift()
      gpuTimes[i]=gl.getQueryParameter(query,gl.QUERY_RESULT)/1e6
      gl.deleteQuery(query)
    }
    current=gl.createQuery()
    gl.beginQuery(ext.TIME_ELAPSED_EXT,current)
  }
  window.gpuEnd=()=>{
    if (ext) {
      gl.endQuery(ext.TIME_ELAPSED_EXT)
      pending.push([tick-1,current])
    }
  }
  const proto=WebGL2RenderingContext.prototype, link=proto.linkProgram
  proto.linkProgram=function(program) {
    link.call(this,program)
    const stages=this.getAttachedShaders(program)
    const code=type=>this.getShaderSource(stages.find(s=>this.getShaderParameter(s,this.SHADER_TYPE)===type))
    const vs=code(this.VERTEX_SHADER)
    if (vs.includes('precision highp sampler2DShadow')) pairs.push([vs,code(this.FRAGMENT_SHADER)])
  }
}
function collect() {
  const gl=document.querySelector('canvas').getContext('webgl2')
  const info=gl.getExtension('WEBGL_debug_renderer_info')
  function stats(first,end) {
    const samples=costs.slice(first,end)
    const delta=samples.slice(1).map(([t],i)=>t-samples[i][0])
    const pct=(xs,f)=>xs.sort((a,b)=>a-b)[Math.floor(xs.length*f)]??null
    return {
      fps:1000*delta.length/(samples.at(-1)[0]-samples[0][0]),
      medianMs:pct(delta,.5), p95Ms:pct(delta,.95),
      cpuMs:pct(samples.map(s=>s[1]),.5),
      gpuMs:pct(gpuTimes.slice(first,end).filter(Number.isFinite),.5)
    }
  }
  return {pairs,gpu:info&&gl.getParameter(info.UNMASKED_RENDERER_WEBGL),error:gl.getError(),
    pixels:[gl.drawingBufferWidth,gl.drawingBufferHeight], outdoor:stats(60,180),tunnel:stats(395,525)}
}
async function bench(browser,dir,out,quality,size) {
  const page=await browser.newPage({viewport:size,deviceScaleFactor:1})
  const errors=[]
  page.on('pageerror',e=>errors.push(e.message))
  page.on('console',m=>{if(m.type()==='error')errors.push(m.text())})
  const host=readFileSync(resolve(dir,'drawnui_host.js'),'utf8')
  const hook='more = module._dui_frame(app, time);'
  if (!host.includes(hook)) throw Error('Host frame hook changed')
  const body=host.replace(hook,
    'if(tick<limit){gpuStart();let a=performance.now();more=module._dui_frame(app,1000+(++tick)*1000/60);costs.push([a,performance.now()-a]);gpuEnd()}else more=1;')
  await page.route('**/*',route=>{
    const path=new URL(route.request().url()).pathname
    if (path==='/drawnui_host.js') return route.fulfill({body,contentType:'application/javascript'})
    if (!['/','/coast.js','/coast.wasm'].includes(path)) return route.fulfill({status:204})
    return route.fulfill({path:resolve(dir,path.slice(1)||'index.html')})
  })
  await page.addInitScript(instrument)
  await page.goto('http://127.0.0.1/?quality='+quality)
  const wait=n=>page.waitForFunction(n=>tick>=n,n,{timeout:90000})
  await wait(24)
  for (const n of [180,205,365,525]) {
    if (n===205) await page.keyboard.press('t')
    if (n===365) await page.keyboard.press('c')
    await page.evaluate(n=>window.limit=n,n)
    await wait(n)
    await page.screenshot({path:resolve(out,n+'.jpg'),quality:96})
  }
  const {pairs,...data}=await page.evaluate(collect)
  if (errors.length || data.error || !pairs.length) throw Error(JSON.stringify({errors,data}))
  pairs.forEach(([v,f],i)=>{
    writeFileSync(resolve(out,i+'.vert'),v)
    writeFileSync(resolve(out,i+'.frag'),f)
  })
  console.log(JSON.stringify({quality,programs:pairs.length,...data}))
  await page.close()
}
const [dir,out,quality='full',width='1440',height='810']=process.argv.slice(2)
if (!dir||!out) throw Error('Usage: node bench.mjs build-dir new-output-dir [full|mobile] [width height]')
mkdirSync(out,{recursive:true})
const browser=await chromium.launch({channel:'chrome',headless:true})
try {await bench(browser,dir,out,quality,{width:+width,height:+height})} finally {await browser.close()}
