"use strict";
/* On the phone the core runs right here as WebAssembly, and `Android` (see MainActivity.java) provides files and
   Bluetooth. On a computer this file does nothing: the pages talk to the LaneLog program instead. */
if(window.Android){
  let X;
  const te=new TextEncoder(),td=new TextDecoder(),mem=()=>new Uint8Array(X.memory.buffer);
  const text=(p,n)=>td.decode(mem().slice(p,p+n));
  const base64=b=>{let s="";for(let i=0;i<b.length;i+=32768)s+=String.fromCharCode(...b.subarray(i,i+32768));return btoa(s)};
  const bytes=s=>Uint8Array.from(atob(s),c=>c.charCodeAt(0));
  const give=b=>{const p=X.lanelog_alloc(b.length+4);new DataView(X.memory.buffer).setUint32(p,b.length,true);mem().set(b,p+4);return p};
  const lend=(b,f)=>{const p=X.lanelog_alloc(b.length);mem().set(b,p);try{return f(p,b.length)}finally{X.lanelog_free(p,b.length)}};
  const app={
    disk_get:(k,kn,n,nn)=>{const v=Android.get(text(k,kn),text(n,nn));return v==null?0:give(bytes(v))},
    disk_put:(k,kn,n,nn,d,dn)=>Android.put(text(k,kn),text(n,nn),base64(mem().slice(d,d+dn)))?1:0,
    disk_delete:(k,kn,n,nn)=>Android.remove(text(k,kn),text(n,nn))?1:0,
    disk_list:(k,kn)=>give(te.encode(Android.list(text(k,kn)))),
    ble_open:()=>Android.bleOpen(),ble_close:()=>Android.bleClose(),ble_send:(p,n)=>Android.bleSend(base64(mem().slice(p,p+n))),
    now_ms:()=>Date.now(),offset_minutes:()=>-new Date().getTimezoneOffset(),
  };
  /* the date library asks for the local time zone through these: LaneLog wants UTC there, which is 0 */
  const glue=new Proxy({},{get:(_,k)=>()=>{if(/throw|getRandomValues/.test(k))throw new Error("the core stopped: "+k);return 0},has:()=>true});
  const ready=(async()=>{
    const code=await(await fetch("/lanelog.wasm")).arrayBuffer(),module=await WebAssembly.compile(code),imports={app};
    for(const i of WebAssembly.Module.imports(module))if(i.module!=="app")(imports[i.module]??={})[i.name]=glue[i.name];
    X=(await WebAssembly.instantiate(module,imports)).exports;
    setInterval(()=>X.lanelog_tick(),150);
  })();
  window.engine={ready,base64,
    async call(method,path,body){
      await ready;
      if(body instanceof Blob)body=new Uint8Array(await body.arrayBuffer());else body=te.encode(body||"");
      const head=te.encode(method+"\n"+path+"\n"),all=new Uint8Array(head.length+body.length);all.set(head);all.set(body,head.length);
      const p=lend(all,(p,n)=>X.lanelog_call(p,n)),n=new DataView(X.memory.buffer).getUint32(p,true),out=mem().slice(p+4,p+4+n);X.lanelog_free(p,n+4);
      let at=0;const line=()=>{const e=out.indexOf(10,at),s=td.decode(out.subarray(at,e));at=e+1;return s};
      const r={status:+line(),mime:line(),name:line()};r.body=out.subarray(at);r.json=()=>JSON.parse(td.decode(r.body));return r;
    },
    event(kind,data){lend(kind===1?bytes(data):te.encode(data||""),(p,n)=>X.lanelog_event(kind,p,n))}};
}
