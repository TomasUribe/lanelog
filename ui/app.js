"use strict";
const $=id=>document.getElementById(id), DAY=864e5;
const KINDS={pool50:"50 m pool",pool25:"25 m pool",open:"Open water",other:"Other pool"};
const COLOR={pool50:"var(--pool50)",pool25:"var(--pool25)",open:"var(--open)",other:"var(--ink2)"};
const EFFORT={easy:["Easy",1.12],steady:["Steady",1.06],threshold:["Threshold",1],fast:["Fast",.93]};
const DEVICE={form:"FORM goggles",garmin:"Garmin"};
const fmtD=(t,o)=>t.toLocaleDateString("en-GB",o||{day:"numeric",month:"short",year:"numeric"});
const mmss=s=>{s=Math.round(s);return Math.floor(s/60)+":"+String(s%60).padStart(2,"0")};
const hm=s=>{const m=Math.round(s/60);return m<60?m+" min":Math.floor(m/60)+" h "+m%60+" min"};
const num=(v,d=0)=>v.toLocaleString("en-US",{minimumFractionDigits:d,maximumFractionDigits:d});
const sum=(a,f)=>a.reduce((n,x)=>n+f(x),0);
const median=a=>{a=[...a].sort((x,y)=>x-y);const m=a.length>>1;return a.length%2?a[m]:(a[m-1]+a[m])/2};
function el(tag,attrs={},...kids){const e=document.createElement(tag);for(const k in attrs)k.startsWith("on")?e[k]=attrs[k]:attrs[k]===false||attrs[k]==null?0:e.setAttribute(k,attrs[k]);e.append(...kids);return e}
function sv(tag,attrs,text){const e=document.createElementNS("http://www.w3.org/2000/svg",tag);for(const k in attrs)e.setAttribute(k,attrs[k]);if(text!=null)e.textContent=text;return e}

const go=h=>{location.hash=h};
const pace=s=>s?mmss(s)+" /100 m":"–";
let D=null,swims=[],shown=[];

async function api(path,o={}){
  const body=o.json!==undefined?JSON.stringify(o.json):o.body;
  let status,v;
  if(window.engine){const r=await engine.call(o.method||"GET",path,body);status=r.status;v=r.json()}
  else{const r=await fetch("/api/"+path,{method:o.method,body,headers:{"X-LaneLog":"1"}});status=r.status;v=await r.json().catch(()=>({}))}
  if(status>=300)throw new Error(v.error||"LaneLog did not answer. Is it still running?");
  return v;
}
/* a link that saves a file, or offers to share it on the phone */
const fileLink=(path,label)=>window.engine?el("button",{onclick:act(async()=>{const r=await engine.call("GET",path);Android.share(r.name,r.mime,engine.base64(r.body))})},label):el("a",{class:"btn",href:"/api/"+path},label);
let toastTimer;
function toast(t){$("toast").textContent=t;$("toast").hidden=false;clearTimeout(toastTimer);toastTimer=setTimeout(()=>{$("toast").hidden=true},5000)}
const act=f=>async e=>{const b=e?.currentTarget;if(b?.tagName==="BUTTON")b.disabled=true;try{await f(e)}catch(x){toast(x.message)}finally{if(b)b.disabled=false}};
async function load(){D=await api("overview");swims=D.swims.map(s=>({...s,t:new Date(s.start)}));shown=swims.filter(s=>!s.hidden)}
const card=(title,sub,...kids)=>el("section",{class:"card wide"},el("h2",{},title),...(sub?[el("p",{class:"sub"},sub)]:[]),...kids);
const plot=id=>[el("div",{class:"legend",id:id+"Legend"}),el("div",{class:"plot",id})];
const stat=(l,v,hero)=>el("div",{class:hero?"hero":""},el("div",{class:"sub"},l),el("div",{class:"v"},v));
const field=(label,input)=>el("label",{class:"f"},label,input);
const options=(o,v)=>Object.entries(o).map(([k,l])=>el("option",{value:k,selected:k===v?"":null},l));

function ticks(lo,hi,steps,want=4){const st=steps.find(s=>(hi-lo)/s<=want+1)||steps[steps.length-1],r=[];for(let v=Math.ceil(lo/st-1e-9)*st;v<=hi+1e-9;v+=st)r.push(v||0);return r}
const PACE=[1,2,5,10,15,20,30,60,120,300,600],NUM=[1,2,5,10,20,50,100,200,500,1000,2000,5000,10000,20000,50000,100000];

function legend(node,kinds,cls,line){node.replaceChildren(...(kinds.length>1?kinds.map(k=>el("span",{},el("i",{class:cls,style:"background:"+COLOR[k]}),KINDS[k])):[]));if(line)node.append(el("span",{},el("i",{class:"ln",style:"background:var(--ink2)"}),line))}

function tipShow(svg,p){
  const tip=$("tip");
  tip.replaceChildren(...p.tip.map(r=>{const d=el("div");if(r.color)d.append(el("i",{style:"background:"+r.color}));if(r.v)d.append(el("b",{},r.v));if(r.l)d.append(el("span",{},r.l));return d}));
  tip.hidden=false;
  const b=svg.getBoundingClientRect(),w=tip.offsetWidth,h=tip.offsetHeight;
  let x=b.left+p.x+14,y=b.top+p.y-h-12;
  if(x+w>innerWidth-8)x=b.left+p.x-w-14;
  tip.style.left=Math.max(8,x)+"px";tip.style.top=Math.max(8,y)+"px";
}
/* pointer and arrow keys share one nearest-mark lookup */
function interact(svg,pts,mark,byX,pick){
  let i=-1;
  const go=n=>{i=n;mark(pts[n]);tipShow(svg,pts[n])},off=()=>{mark(null);$("tip").hidden=true};
  svg.addEventListener("pointermove",e=>{
    const b=svg.getBoundingClientRect(),x=e.clientX-b.left,y=e.clientY-b.top;let best=-1,d=1/0;
    pts.forEach((p,n)=>{const q=byX?Math.abs(p.x-x):Math.hypot(p.x-x,p.y-y);if(q<d){d=q;best=n}});
    if(d<=(byX?40:30))go(best);else{i=-1;off()}
  });
  svg.addEventListener("pointerleave",off);svg.addEventListener("blur",off);
  svg.addEventListener("click",()=>{if(pick&&i>=0)pick(pts[i])});
  svg.addEventListener("keydown",e=>{
    const s={ArrowRight:1,ArrowLeft:-1}[e.key];
    if(s){e.preventDefault();go(Math.min(pts.length-1,Math.max(0,i<0?(s>0?0:pts.length-1):i+s)))}
    if(e.key==="Enter"&&pick&&i>=0)pick(pts[i]);
  });
}
function frame(box,h,label,yt,y,fmt){
  const W=Math.max(280,box.clientWidth),svg=sv("svg",{viewBox:`0 0 ${W} ${h}`,height:h,tabindex:0,role:"img","aria-label":label});
  for(const v of yt){svg.append(sv("line",{x1:48,x2:W-8,y1:y(v),y2:y(v),stroke:"var(--grid)"}),sv("text",{x:40,y:y(v)+4,"text-anchor":"end"},fmt(v)))}
  box.replaceChildren(svg);return{svg,W};
}
const empty=(box,t)=>box.replaceChildren(el("div",{class:"empty"},t));
function table(box,head,rows){box.replaceChildren(el("table",{},el("thead",{},el("tr",{},...head.map(h=>el("th",{},h)))),el("tbody",{},...rows.map(r=>el("tr",{},...r.map(c=>el("td",{},c)))))))}

function volume(list,from,to){
  const box=$("vol"),weekly=(to-from)/DAY<=120,bins=[];
  $("volTitle").textContent="Distance per "+(weekly?"week":"month");
  const kinds=Object.keys(KINDS).filter(k=>list.some(s=>s.kind===k));
  legend($("volLegend"),kinds,"sq");
  if(!list.length){empty(box,"No swims in this period.");$("volTable").replaceChildren();return}
  let c=weekly?new Date(from.getFullYear(),from.getMonth(),from.getDate()-(from.getDay()+6)%7):new Date(from.getFullYear(),from.getMonth(),1);
  while(c<=to){const n=weekly?new Date(c.getFullYear(),c.getMonth(),c.getDate()+7):new Date(c.getFullYear(),c.getMonth()+1,1);
    const l=list.filter(s=>s.t>=c&&s.t<n),b={a:c,l,total:sum(l,s=>s.m)};for(const k of kinds)b[k]=sum(l.filter(s=>s.kind===k),s=>s.m);bins.push(b);c=n}
  const name=b=>weekly?"Week of "+fmtD(b.a):fmtD(b.a,{month:"long",year:"numeric"});
  const h=240,top=18,bot=h-26,max=Math.max(...bins.map(b=>b.total)),yt=ticks(0,max,NUM.map(x=>x*100)),y=v=>bot-(bot-top)*v/max;
  const {svg,W}=frame(box,h,"Distance over time, stacked by type of water. Use the arrow keys to read values.",yt,y,v=>num(v/1000,yt[1]%1000?1:0)+(v===yt[yt.length-1]?" km":""));
  const bw=(W-60)/bins.length,w=Math.min(24,bw-2),every=Math.ceil(46/bw),pts=[];
  bins.forEach((b,i)=>{
    const x=50+bw*(i+.5),g=sv("g",{});let base=0;const parts=kinds.filter(k=>b[k]);
    parts.forEach((k,n)=>{const y0=y(base)-(n?2:0),y1=Math.min(y(base+b[k]),y0-1),r=n===parts.length-1?Math.min(4,y0-y1,w/2):0;base+=b[k];
      g.append(sv("path",{d:`M${x-w/2},${y0}V${y1+r}q0,${-r} ${r},${-r}H${x+w/2-r}q${r},0 ${r},${r}V${y0}Z`,fill:COLOR[k]}))});
    svg.append(g);
    if(i%every===0)svg.append(sv("text",{x,y:h-8,"text-anchor":"middle"},weekly?fmtD(b.a,{day:"numeric",month:"short"}):fmtD(b.a,{month:"short"})+(b.a.getMonth()===0||i===0?" "+String(b.a.getFullYear()).slice(2):"")));
    pts.push({x,y:y(b.total),g,tip:[{v:num(b.total/1000,1)+" km",l:b.l.length+(b.l.length===1?" swim":" swims")},...(kinds.length>1?parts.map(k=>({color:COLOR[k],v:num(b[k]/1000,1)+" km",l:KINDS[k]})):[]),{l:name(b)}]});
  });
  svg.append(sv("line",{x1:48,x2:W-8,y1:bot,y2:bot,stroke:"var(--axis)"}));
  interact(svg,pts,p=>pts.forEach(q=>q.g.setAttribute("opacity",!p||p===q?1:.45)),true);
  table($("volTable"),[weekly?"Week":"Month","Swims",...kinds.map(k=>KINDS[k]+" (km)"),"Total (km)"],bins.filter(b=>b.l.length).reverse().map(b=>[name(b),b.l.length,...kinds.map(k=>num(b[k]/1000,1)),num(b.total/1000,1)]));
}

function dots(id,list,key,o,from,to){
  const box=$(id);if(!box)return;list=list.filter(s=>s[key]!=null);
  /* the trend follows one kind of water: mixing them would show a change of venue as a change of form */
  const kinds=Object.keys(KINDS).filter(k=>list.some(s=>s.kind===k)),main=kinds.map(k=>list.filter(s=>s.kind===k)).sort((a,b)=>b.length-a.length)[0]||[];
  const trend=[];for(let i=3;i<main.length-3;i++){const w=main.slice(i-3,i+4),q={t:main[i].t,v:median(w.map(s=>s[key]))},g=trend[trend.length-1];g&&q.t-g[g.length-1].t<45*DAY?g.push(q):trend.push([q])}
  const lines=trend.filter(g=>g.length>2);
  legend($(o.legend),kinds,"",lines.length?`Trend, ${KINDS[main[0].kind]} (median of 7 swims)`:"");
  if(!list.length)return empty(box,o.none);
  const h=o.h,top=14,bot=h-28,vs=list.map(s=>s[key]),pad=Math.max(2,(Math.max(...vs)-Math.min(...vs))*.08),lo=Math.min(...vs)-pad,hi=Math.max(...vs)+pad;
  const y=v=>o.flip?top+(bot-top)*(v-lo)/(hi-lo):bot-(bot-top)*(v-lo)/(hi-lo);
  const {svg,W}=frame(box,h,o.label+" Use the arrow keys to read values.",ticks(lo,hi,o.steps),y,o.fmt);
  const x=t=>58+(W-76)*(t-from)/Math.max(1,to-from);
  const months=[];for(let c=new Date(from.getFullYear(),from.getMonth()+1,1);c<=to;c=new Date(c.getFullYear(),c.getMonth()+1,1))months.push(c);
  if(months.length<2)[from,to].forEach((t,i)=>svg.append(sv("text",{x:x(t),y:h-8,"text-anchor":i?"end":"start"},fmtD(t,{day:"numeric",month:"short"}))));
  else{const ev=Math.ceil(months.length/((W-76)/64));months.forEach((c,i)=>{if(i%ev===0)svg.append(sv("text",{x:Math.min(x(c),W-28),y:h-8,"text-anchor":"middle"},fmtD(c,{month:"short"})+" "+String(c.getFullYear()).slice(2)))})}
  svg.append(sv("line",{x1:48,x2:W-8,y1:bot,y2:bot,stroke:"var(--axis)"}));
  for(const g of lines){svg.append(sv("polyline",{points:g.map(q=>x(q.t)+","+y(q.v)).join(" "),fill:"none",stroke:"var(--ink2)","stroke-width":2,"stroke-linejoin":"round","stroke-linecap":"round"}))}
  const pts=list.map(s=>{const p={x:x(s.t),y:y(s[key]),s,tip:[{color:COLOR[s.kind],v:o.val(s[key])},{l:num(s.m)+" m, "+KINDS[s.kind].toLowerCase()},{l:fmtD(s.t)}]};
    p.c=sv("circle",{cx:p.x,cy:p.y,r:4.5,fill:COLOR[s.kind],stroke:"var(--surface)","stroke-width":2});svg.append(p.c);return p});
  svg.style.cursor="pointer";
  interact(svg,pts,p=>pts.forEach(q=>q.c.setAttribute("r",p===q?7:4.5)),false,p=>go("#/swim/"+p.s.id));
}

function lengths(s){
  const box=$("len"),all=s.lengths;
  if(!all.length){$("lenSub").textContent="";empty(box,"This swim has no lengths: open water is not split into laps of a pool.");$("lenTable").replaceChildren();return}
  let rest=0,n=0;const a=[];
  for(const {active:type,secs:sec,strokes:st,rate,stroke} of all){if(type){a.push({n:++n,sec,st,rate,stroke,rest});rest=0}else rest+=sec}
  const med=median(a.map(l=>l.sec)),form=s.device==="form";
  $("lenSub").textContent=`Seconds for each ${s.pool} m length. ${num(s.m)} m, typical length ${num(med)} s. Wider gaps are rests at the wall of 10 seconds or more.`+(s.fast?` ${s.fast} length${s.fast>1?"s look":" looks"} too fast to be a full ${s.pool} m, so the recorded distance may be too high. Pace leaves ${s.fast>1?"them":"it"} out.`:"");
  const h=220,top=14,bot=h-26,max=Math.max(...a.map(l=>l.sec)),y=v=>bot-(bot-top)*v/max;
  const {svg,W}=frame(box,h,"Time of each length. Use the arrow keys to read values.",ticks(0,max,NUM),y,v=>v+(v?"":" s"));
  const gaps=a.filter(l=>l.rest>=10&&l.n>1).length,bw=(W-60)/(a.length+gaps*.8),w=Math.max(1,Math.min(24,bw-Math.min(2,bw*.3)));let x=50,last=-99;
  const strokes=l=>l.st?l.st+(form?" strokes":" arm cycles"):"";
  const pts=a.map(l=>{if(l.rest>=10&&l.n>1)x+=bw*.8;const cx=x+bw/2,y1=y(l.sec),r=Math.min(4,w/2,bot-y1);x+=bw;
    const c=sv("path",{d:`M${cx-w/2},${bot}V${y1+r}q0,${-r} ${r},${-r}H${cx+w/2-r}q${r},0 ${r},${r}V${bot}Z`,fill:COLOR[s.kind]});svg.append(c);
    if((l.n===1||l.n%5===0)&&cx-last>26){svg.append(sv("text",{x:cx,y:h-8,"text-anchor":"middle"},l.n));last=cx}
    return{x:cx,y:y1,c,tip:[{v:num(l.sec,1)+" s",l:"length "+l.n},{l:[l.stroke,strokes(l)].filter(Boolean).join(", ")},...(l.rest?[{l:"after "+num(l.rest)+" s rest"}]:[])]}});
  svg.append(sv("line",{x1:48,x2:W-8,y1:bot,y2:bot,stroke:"var(--axis)"}));
  interact(svg,pts,p=>pts.forEach(q=>q.c.setAttribute("opacity",!p||p===q?1:.45)),true);
  table($("lenTable"),["Length","Time (s)","Stroke",form?"Strokes":"Arm cycles","Rest before (s)"],a.map(l=>[l.n,num(l.sec,1),l.stroke||"–",l.st||"–",l.rest?num(l.rest):"–"]));
}

/* a plain line chart over x = seconds or dates */
function line(id,series,o){
  const box=$(id),all=series.flatMap(s=>s.p);if(all.length<2)return empty(box,o.none);
  const h=o.h||210,top=14,bot=h-28,xs=all.map(p=>p[0]),x0=Math.min(...xs),x1=Math.max(...xs),ys=all.map(p=>p[1]),lo=o.zero?0:Math.min(...ys)-3,hi=Math.max(...ys)*1.02+1;
  const y=v=>bot-(bot-top)*(v-lo)/(hi-lo),{svg,W}=frame(box,h,o.label+" Use the arrow keys to read values.",ticks(lo,hi,NUM),y,v=>num(v)),x=v=>58+(W-76)*(v-x0)/Math.max(1e-9,x1-x0);
  for(const s of series)svg.append(sv("polyline",{points:s.p.map(p=>x(p[0]).toFixed(1)+","+y(p[1]).toFixed(1)).join(" "),fill:"none",stroke:s.color,"stroke-width":2,"stroke-linejoin":"round"}));
  svg.append(sv("line",{x1:48,x2:W-8,y1:bot,y2:bot,stroke:"var(--axis)"}));
  [[x0,"start"],[(x0+x1)/2,"middle"],[x1,"end"]].forEach(([v,a])=>svg.append(sv("text",{x:x(v),y:h-8,"text-anchor":a},o.x(v))));
  const mark=sv("line",{y1:top,y2:bot,stroke:"var(--axis)",visibility:"hidden"});svg.append(mark);
  interact(svg,series[0].p.map((p,i)=>({x:x(p[0]),y:y(p[1]),tip:[...series.map(s=>({color:s.color,v:num(s.p[i][1]),l:s.name})),{l:o.x(p[0])}]})),p=>{mark.setAttribute("visibility",p?"visible":"hidden");if(p){mark.setAttribute("x1",p.x);mark.setAttribute("x2",p.x)}},true);
}

const F={period:"365",water:"all",sort:"t",dir:-1,more:false};
function filters(redraw){
  const sel=(k,o)=>el("select",{onchange:e=>{F[k]=e.target.value;redraw()}},...options(o,F[k]));
  return el("div",{class:"filters"},
    el("label",{},"Period ",sel("period",{30:"Last 30 days",90:"Last 90 days",365:"Last 12 months",year:"This year",all:"All time"})),
    el("label",{},"Water ",sel("water",{all:"All",...KINDS})));
}
function pick(list){
  const now=new Date(),p=F.period,from=p==="all"?(list[0]?.t||now):p==="year"?new Date(now.getFullYear(),0,1):new Date(now-p*DAY);
  return{from,now,view:list.filter(s=>s.t>=from&&s.t<=now&&(F.water==="all"||s.kind===F.water))};
}

function welcome(){
  return el("div",{class:"stack"},card("Welcome to LaneLog",`Your swims stay on this ${window.engine?"phone":"computer"}. Start by adding some:`,el("div",{class:"row",style:"margin-top:14px"},importer("p"),el("button",{onclick:()=>go("#/goggles")},"Copy from goggles")),
    el("p",{class:"sub",style:"margin-top:14px"},"Works with .fit files from any watch and with the .zip that the FORM app exports.")));
}
function importer(cls=""){
  const input=el("input",{type:"file",multiple:"",accept:window.engine?"*/*":".fit,.zip",hidden:"",onchange:act(async e=>{
    let n=0,k=0,bad=[];
    for(const f of e.target.files){const r=await api("import?name="+encodeURIComponent(f.name),{method:"POST",body:f});n+=r.new;k+=r.known;bad.push(...r.skipped)}
    e.target.value="";await load();route();toast(`${n} new, ${k} already here`+(bad.length?`, ${bad.length} skipped (${bad[0]})`:""));
  })});
  return el("span",{},input,el("button",{class:cls,onclick:()=>input.click()},"Add files"));
}

const ICON={
  today:"M12 3v2m0 14v2m9-9h-2M5 12H3m14.8-5.8-1.4 1.4M7.6 16.4l-1.4 1.4m11.6 0-1.4-1.4M7.6 7.6 6.2 6.2M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8",
  swims:"M3 17c1.5 0 1.5 1 3 1s1.5-1 3-1 1.5 1 3 1 1.5-1 3-1 1.5 1 3 1 1.5-1 3-1M5 13l5-3-2.5-3.500L13 5l4 7M18.5 8.500a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3",
  train:"M9 3h6M12 7v6l3 2M12 21a8 8 0 1 0 0-16 8 8 0 0 0 0 16",
  progress:"M4 19V5m0 14h16M8 15l4-5 3 3 5-7",
  goggles:"M3 10h18M4 10v2a4 4 0 0 0 7 2.500c.5-.7 1.5-.7 2 0A4 4 0 0 0 20 12v-2",
  settings:"M4 7h10m4 0h2M4 17h2m4 0h10M16 5v4M8 15v4"};
const icon=k=>{const g=sv("svg",{viewBox:"0 0 24 24",width:24,height:24,fill:"none",stroke:"currentColor","stroke-width":1.8,"stroke-linecap":"round","stroke-linejoin":"round","aria-hidden":"true"});g.append(sv("path",{d:ICON[k]}));return g};
/* a lane rope: beads fill up from the left */
const rope=(share,label)=>el("div",{class:"rope",role:"progressbar","aria-label":label,"aria-valuemin":0,"aria-valuemax":100,"aria-valuenow":Math.round(Math.min(1,share)*100)},el("i",{style:`width:${Math.min(100,share*100)}%`}));
const describe=w=>w.steps.map(s=>`${s.reps>1?s.reps+" × ":""}${s.metres} m ${EFFORT[s.effort][0].toLowerCase()}`).join(", ");
const swimCard=s=>el("a",{class:"swim"+(s.hidden?" off":""),href:"#/swim/"+s.id},el("i",{style:"background:"+COLOR[s.kind]}),el("div",{},el("b",{},num(s.m)+" m"),el("span",{},fmtD(s.t,{weekday:"short",day:"numeric",month:"short",year:s.t.getFullYear()===new Date().getFullYear()?undefined:"numeric"})+" · "+KINDS[s.kind]+(s.hidden?" · left out":"")),...(s.note?[el("span",{class:"n"},s.note.slice(0,80))]:[])),el("div",{class:"r"},el("b",{},s.pace?mmss(s.pace):"–"),el("span",{},mmss(s.sec))));

async function today(main){
  if(!swims.length)return main.replaceChildren(welcome());
  const c=await api("coach");if(!/^#?\/?$/.test(location.hash))return;
  const goal=D.settings.weekly_goal_m,w=c.workout,last=shown.at(-1);
  const use=async play=>{const id=w.id||(await api("workouts",{method:"POST",json:w})).id;go((play?"#/play/":"#/workout/")+id)};
  main.replaceChildren(el("div",{class:"stack today"},
    el("section",{class:"hero"},el("p",{class:"eyebrow"},"Your coach"),el("h1",{},c.headline),el("p",{},c.reason),...(w?[el("div",{class:"set"},el("b",{},w.name),el("span",{},`${num(w.metres)} m: ${describe(w)}`)),el("div",{class:"row"},el("button",{class:"p",onclick:act(()=>use(true))},"Start"),el("button",{onclick:act(()=>use(false))},"Look inside"))]:[])),
    el("div",{class:"grid"},
      el("section",{class:"card"},el("h2",{},"This week"),el("p",{class:"big"},num(c.week_m/1000,1)+" km",goal?el("small",{},` of ${num(goal/1000,1)} km`):""),...(goal?[rope(c.week_m/goal,"Weekly goal")]:[]),el("p",{class:"sub"},[c.week_swims+(c.week_swims===1?" swim":" swims"),c.streak>1?c.streak+" weeks in a row":"",goal?"":"Set a weekly goal in Settings"].filter(Boolean).join(" · "))),
      el("section",{class:"card"},el("h2",{},"Last swim"),swimCard(last),...(c.last&&c.last.id===last.id?[el("p",{class:"sub"},c.last.headline)]:[]))),
    ...(c.focus?[el("section",{class:"card"},el("p",{class:"eyebrow"},"Work on"),el("h2",{},c.focus.title),el("p",{},c.focus.why),el("p",{},c.focus.tip),el("div",{class:"drills"},...c.focus.drills.map(d=>el("div",{},el("b",{},d.name),el("span",{},d.how)))))]:[]),
    el("div",{class:"row"},el("button",{onclick:()=>go("#/goggles")},"Copy from goggles"),importer())));
}

function overview(main){
  if(!swims.length)return main.replaceChildren(welcome());
  const {from,now,view}=pick(shown),m=sum(view,s=>s.m),paced=view.filter(s=>s.pace);
  const today=D.fitness.at(-1),cut=D.fitness.filter(d=>new Date(d.day+"T12:00")>=from);
  main.replaceChildren(el("div",{class:"top"},el("h1",{},"Progress")),filters(()=>overview(main)),
    el("div",{class:"stats"},stat("Distance",num(m/1000,1)+" km",true),stat("Swims",view.length),stat("Time swimming",hm(sum(view,s=>s.sec))),stat("Typical pace",paced.length?pace(median(paced.map(s=>s.pace))):"–"),stat("Threshold pace",pace(D.threshold))),
    el("div",{class:"grid"},
      el("section",{class:"card wide"},el("h2",{id:"volTitle"},"Distance"),el("div",{class:"legend",id:"volLegend"}),el("div",{class:"plot",id:"vol"}),el("details",{},el("summary",{},"Show as table"),el("div",{class:"scroll",id:"volTable"}))),
      card("Pace per 100 m","One dot per swim, without rests at the wall. Higher is faster. Select a dot to open the swim.",...plot("pace")),
      card("Training load",today?`Fitness is your 6-week average, fatigue your 1-week average. Today: fitness ${num(today.fitness)}, fatigue ${num(today.fatigue)}. One hour at threshold pace counts as 100.`:"Needs a threshold pace. Swim a hard 200 m and 400 m, or enter one in Settings.",...plot("fit")),
      ...[["rate","Stroke rate","Strokes per minute in freestyle, from goggles"],["swolf","SWOLF","Seconds plus strokes per length. Lower is more efficient. Compare only the same pool length"]].map(([id,t,s])=>{const c=card(t,s,...plot(id));c.className="card";return c})),el("div",{id:"records",class:"stack",style:"margin-top:16px"}));
  records($("records"),view);
  volume(view,from,now);
  const no="No swims with this data in this period.";
  dots("pace",view,"pace",{h:300,flip:true,steps:PACE,fmt:mmss,val:pace,label:"Pace of each swim over time.",legend:"paceLegend",none:no},from,now);
  dots("rate",view,"rate",{h:210,steps:NUM,fmt:v=>num(v),val:v=>num(v)+" strokes/min",label:"Stroke rate of each swim over time.",legend:"rateLegend",none:no},from,now);
  dots("swolf",view,"swolf",{h:210,steps:NUM,fmt:v=>num(v),val:v=>num(v),label:"SWOLF of each swim over time.",legend:"swolfLegend",none:no},from,now);
  const S=[{name:"Fitness",color:"var(--pool50)",k:"fitness"},{name:"Fatigue",color:"var(--open)",k:"fatigue"}];
  $("fitLegend").replaceChildren(...S.map(s=>el("span",{},el("i",{class:"ln",style:"background:"+s.color}),s.name)));
  line("fit",S.map(s=>({...s,p:cut.map(d=>[+new Date(d.day+"T12:00"),d[s.k]])})),{zero:true,label:"Fitness and fatigue over time.",x:v=>fmtD(new Date(v)),none:"Not enough swims in this period."});
}

const COLS=[["t","Date",s=>fmtD(s.t)],["kind","Water",s=>KINDS[s.kind],"l"],["m","Distance",s=>num(s.m)+" m"],["sec","Swim time",s=>mmss(s.sec)],["pace","Pace /100 m",s=>s.pace?mmss(s.pace):"–"],["swolf","SWOLF",s=>s.swolf?num(s.swolf):"–"],["hr","Avg heart rate",s=>s.hr?num(s.hr):"–"],["load","Load",s=>s.load?num(s.load):"–"],["note","Note",s=>s.note?s.note.slice(0,40):"","l"]];
function list(main){
  if(!swims.length)return main.replaceChildren(welcome());
  const {view}=pick(swims),rows=[...view].sort((a,b)=>{const x=a[F.sort],y=b[F.sort];if(x==null||y==null)return(x==null)-(y==null);return(x>y?1:x<y?-1:0)*F.dir});
  const head=COLS.map(([k,l,,c])=>{const on=F.sort===k;return el("th",{class:c||"","aria-sort":on?(F.dir>0?"ascending":"descending"):"none"},el("button",{onclick:()=>{F.dir=on?-F.dir:(["pace","kind","swolf"].includes(k)?1:-1);F.sort=k;list(main)}},l+(on?(F.dir>0?" ↑":" ↓"):"")))});
  main.replaceChildren(el("div",{class:"top"},el("h1",{},"Swims"),el("div",{class:"row"},fileLink("swims.csv","Table"),importer())),filters(()=>list(main)),
    el("div",{class:"cards"},...[...view].reverse().slice(0,F.more?1/0:25).map(swimCard)),
    el("section",{class:"card tablecard"},el("div",{class:"scroll wideonly"},el("table",{},el("thead",{},el("tr",{},...head)),el("tbody",{},...rows.slice(0,F.more?1/0:25).map(s=>el("tr",{style:s.hidden?"opacity:.5":null},...COLS.map(([k,,f,c])=>el("td",{class:c||""},k==="t"?el("a",{href:"#/swim/"+s.id},f(s)+(s.hidden?" (left out)":"")):f(s)))))))),
      ...(rows.length>25&&!F.more?[el("button",{class:"more",onclick:()=>{F.more=true;list(main)}},`Show all ${rows.length} swims`)]:[]),...(rows.length?[]:[el("div",{class:"empty"},"No swims match these filters.")])));
}

async function detail(main,id){
  const s=swims.find(x=>x.id===id);if(!s)return go("#/swims");
  const d=await api("swims/"+encodeURIComponent(id));if(!location.hash.endsWith(id))return;
  const i=swims.indexOf(s),nav=(n,t)=>swims[n]?el("a",{href:"#/swim/"+swims[n].id},t):"",note=el("textarea",{"aria-label":"Note",maxlength:4000},s.note);
  const hide=el("input",{type:"checkbox",checked:s.hidden?"":null}),rests=d.lengths.filter(l=>!l.active&&l.secs>=10);
  main.replaceChildren(el("div",{class:"top"},el("h1",{},fmtD(s.t,{weekday:"long",day:"numeric",month:"long",year:"numeric"})),el("div",{class:"row"},nav(i-1,"Earlier"),nav(i+1,"Later"))),
    el("p",{class:"sub",style:"margin-bottom:18px"},[s.t.toLocaleTimeString("en-GB",{hour:"2-digit",minute:"2-digit"}),KINDS[s.kind],"recorded by "+(DEVICE[s.device]||s.device),s.also.length?"also recorded by another device":""].filter(Boolean).join(" · ")),
    el("div",{class:"stats"},stat("Distance",num(s.m)+" m",true),stat("Swim time",mmss(s.sec)),stat("Pace",pace(s.pace)),...(rests.length?[stat("Rest",hm(sum(rests,l=>l.secs)))]:[]),...(s.swolf?[stat("SWOLF",num(s.swolf))]:[]),...(s.hr?[stat("Avg heart rate",num(s.hr))]:[]),...(s.load?[stat("Load",num(s.load))]:[])),
    ...(d.review?[el("section",{class:"card review"},el("p",{class:"eyebrow"},"Your coach"),el("h2",{},d.review.headline),el("div",{class:"skills"},...d.review.skills.map(k=>el("details",{},el("summary",{},el("span",{},k.title),el("b",{},(k.key==="drift"||k.key==="fade")&&k.value>0?"+"+num(k.value,1)+k.unit:num(k.value,k.unit?1:0)+k.unit),el("em",{class:k.verdict},{better:"Better",worse:"Off usual",usual:"As usual",new:"New"}[k.verdict]||"")),el("p",{},k.meaning+(k.usual!=null?` Your usual: ${num(k.usual,k.unit?1:0)}${k.unit}.`:"")),...(k.verdict==="worse"?[el("p",{},k.tip)]:[])))))]:[]),
    el("div",{class:"grid"},
      ...(d.lengths.length?[el("section",{class:"card wide"},el("h2",{},"Lengths"),el("p",{class:"sub",id:"lenSub"}),el("div",{class:"plot",id:"len"}),el("details",{},el("summary",{},"Show as table"),el("div",{class:"scroll",id:"lenTable"})))]:[]),
      ...(d.track.length>1?[card("Route","North is up.",el("div",{class:"plot",id:"track"}))]:[]),
      ...(d.hr.length>1?[card("Heart rate",d.zones?"":"Enter your maximum heart rate in Settings to see zones.",el("div",{class:"plot",id:"hr"}),...(d.zones?[el("div",{class:"scroll",id:"zones"})]:[]))]:[]),
      ...(Object.keys(s.best).length?[card("Fastest non-stop freestyle","",el("div",{class:"scroll",id:"sb"}))]:[]),
      card("Note","",el("div",{style:"margin-top:10px"},note),el("label",{class:"c"},hide,"Leave this swim out of totals, records and charts"),el("div",{class:"row",style:"margin-top:14px"},el("button",{class:"p",onclick:act(async()=>{await api("swims/"+encodeURIComponent(id),{method:"PUT",json:{note:note.value,hidden:hide.checked}});await load();toast("Saved")})},"Save"),fileLink(`swims/${id}/fit`,window.engine?"Share file":"Original file"),...(d.track.length?[fileLink(`swims/${id}/gpx`,"GPX route")]:[])))));
  if($("len"))lengths({...s,lengths:d.lengths});
  if($("hr"))line("hr",[{name:"beats per minute",color:"var(--open)",p:d.hr}],{label:"Heart rate during the swim.",x:mmss,none:""});
  if($("zones"))table($("zones"),["Zone","Range (bpm)","Time"],d.zones.map((z,n)=>[["1 Very easy","2 Easy","3 Steady","4 Hard","5 Maximum"][n],`${Math.round(D.settings.max_hr*(.5+n/10))}–${Math.round(D.settings.max_hr*(.6+n/10))}`,mmss(z)]));
  if($("sb"))table($("sb"),["Distance","Time","Pace /100 m"],Object.entries(s.best).map(([m,t])=>[num(+m)+" m",mmss(t),mmss(t/m*100)]));
  if($("track"))route2d(d.track);
}
function route2d(t){
  const k=Math.cos(t[0][0]*Math.PI/180),P=t.map(([a,b])=>[b*k,-a]),xs=P.map(p=>p[0]),ys=P.map(p=>p[1]),x0=Math.min(...xs),y0=Math.min(...ys),w=Math.max(...xs)-x0,h=Math.max(...ys)-y0,box=$("track"),W=box.clientWidth,H=300,f=Math.min((W-40)/Math.max(w,1e-9),(H-40)/Math.max(h,1e-9));
  const X=p=>[(W-w*f)/2+(p[0]-x0)*f,(H-h*f)/2+(p[1]-y0)*f],svg=sv("svg",{viewBox:`0 0 ${W} ${H}`,height:H,role:"img","aria-label":"Route of the swim"}),[a,b]=[X(P[0]),X(P.at(-1))];
  svg.append(sv("polyline",{points:P.map(p=>X(p).map(v=>v.toFixed(1)).join(",")).join(" "),fill:"none",stroke:"var(--open)","stroke-width":2.5,"stroke-linejoin":"round"}),sv("circle",{cx:a[0],cy:a[1],r:5,fill:"var(--ink)"}),sv("text",{x:a[0]+9,y:a[1]-6},"Start"),sv("circle",{cx:b[0],cy:b[1],r:5,fill:"var(--open)",stroke:"var(--ink)"}));
  box.replaceChildren(svg);
}

function records(main,view){
  const rows=D.distances.map(d=>{let b=null;for(const s of view){const v=s.best[d];if(v&&(!b||v<b.v))b={v,s}}return b&&[num(d)+" m",mmss(b.v),mmss(b.v/d*100),el("a",{href:"#/swim/"+b.s.id},fmtD(b.s.t)),KINDS[b.s.kind]]}).filter(Boolean);
  const top=(t,f,v)=>{const s=[...view].filter(x=>f(x)).sort((a,b)=>f(b)-f(a))[0];return s?[t,v(s),el("a",{href:"#/swim/"+s.id},fmtD(s.t))]:null};
  main.replaceChildren(
    card("Fastest non-stop freestyle","In a pool. Lengths too fast to be real are skipped.",el("div",{class:"scroll",id:"best"})),card("Biggest swims","",el("div",{class:"scroll",id:"big"})),card("What you could swim","Estimated from your best 200 m and 400 m of the last six months. Longer distances assume you have trained for them.",el("div",{class:"scroll",id:"pred"})));
  api("coach").then(c=>{if($("pred"))c.predictions.length?table($("pred"),["Distance","Time","Pace /100 m"],c.predictions.map(([d,t])=>[num(d)+" m",mmss(t),mmss(t/d*100)])):empty($("pred"),"Swim a hard 200 m and 400 m to unlock this. The Pace test workout does both.")}).catch(()=>{});
  rows.length?table($("best"),["Distance","Time","Pace /100 m","Date","Pool"],rows):empty($("best"),"No non-stop pool freestyle in this period.");
  const big=[top("Longest swim",s=>s.m,s=>num(s.m)+" m"),top("Longest open water swim",s=>s.kind==="open"?s.m:0,s=>num(s.m)+" m"),top("Most time swimming",s=>s.sec,s=>hm(s.sec)),top("Highest load",s=>s.load||0,s=>num(s.load))].filter(Boolean);
  big.length?table($("big"),["","Result","Date"],big):empty($("big"),"No swims in this period.");
}

const target=e=>D.threshold?mmss(D.threshold*EFFORT[e][1]):"–";
async function workouts(main){
  const w=await api("workouts");if(location.hash!=="#/train")return;
  const row=x=>el("div",{class:"workout"+(x.done?" off":"")},el("a",{href:x.id?"#/workout/"+x.id:"#/train",onclick:x.id?null:e=>{e.preventDefault();act(async()=>{const r=await api("workouts",{method:"POST",json:x});go("#/workout/"+r.id)})()}},el("b",{},x.name),el("span",{},`${num(x.metres)} m · ${describe(x)}`)),x.id?el("button",{onclick:()=>go("#/play/"+x.id),"aria-label":"Start "+x.name},x.done?"Again":"Start"):"");
  const tab=a=>el("div",{class:"workouts"},...a.map(row)),mine=w.saved.filter(x=>!x.plan),plan=w.saved.filter(x=>x.plan),left=plan.filter(x=>!x.done);
  const n=(v,a,b)=>el("input",{type:"number",value:v,min:a,max:b}),wk=n(8,1,16),per=n(3,1,7),aim=el("select",{},...options({balanced:"A bit of everything",speed:"Get faster",distance:"Swim further",technique:"Swim better"},"balanced")),m=n(Math.round((median(shown.slice(-20).map(s=>s.m))||1500)/100)*100,500,8000);
  main.replaceChildren(el("div",{class:"top"},el("h1",{},"Train"),el("button",{class:"p",onclick:act(async()=>{const r=await api("workouts",{method:"POST",json:{name:"New workout",steps:[{section:"Warm-up",reps:1,metres:200,stroke:"freestyle",effort:"easy",rest:30}]}});go("#/workout/"+r.id)})},"New workout")),
    ...(plan.length?[card("Your plan",left.length?`${plan.length-left.length} of ${plan.length} done`:"Finished. Well swum.",rope((plan.length-left.length)/plan.length,"Plan progress"),tab(left.slice(0,4)),el("div",{class:"row",style:"margin-top:12px"},...(left.length>4?[el("details",{class:"grow"},el("summary",{},`Later (${left.length-4})`),tab(left.slice(4)))]:[]),el("button",{onclick:act(async()=>{if(!confirm("Delete the whole plan?"))return;for(const x of plan)await api("workouts/"+x.id,{method:"DELETE"});workouts(main)})},"Delete plan")))]:[]),
    ...(mine.length?[card("Your workouts","",tab(mine))]:[]),
    card("Library","Open one to change it or swim it. Paces follow your threshold pace.",tab(w.ideas)),
    card("Make a plan","Weeks grow by about 7%, and every fourth week is lighter. The coach on the Today page then follows it.",el("div",{class:"row"},field("Goal",aim),field("Weeks",wk),field("Swims per week",per),field("Metres per swim now",m)),el("div",{style:"margin-top:14px"},el("button",{onclick:act(async()=>{const r=await api("plan",{method:"POST",json:{goal:aim.value,weeks:+wk.value,per_week:+per.value,metres:+m.value}});await workouts(main);toast(r.added+" workouts added")})},"Create plan"))));
}
async function editor(main,id){
  const w=(await api("workouts")).saved.find(x=>x.id===+id);if(!w)return go("#/train");
  const name=el("input",{value:w.name,"aria-label":"Name",maxlength:100,style:"font-size:18px;width:min(100%,420px)"}),note=el("textarea",{"aria-label":"Note"},w.note);
  const S=w.steps,total=el("p",{class:"sub"}),body=el("tbody");
  const draw=()=>{
    total.textContent=num(sum(S,s=>s.reps*s.metres))+" m in total";
    const inp=(s,k,type,lbl)=>el("input",{type,class:type==="text"?"t":"",value:s[k]??"","aria-label":lbl,oninput:e=>{s[k]=type==="number"?+e.target.value:e.target.value;total.textContent=num(sum(S,s=>s.reps*s.metres))+" m in total"}});
    body.replaceChildren(...S.map((s,i)=>{const p=el("td",{"data-l":"Pace /100 m"},target(s.effort));return el("tr",{},el("td",{"data-l":"Section"},inp(s,"section","text","Section")),el("td",{"data-l":"Repeats"},inp(s,"reps","number","Repeats")),el("td",{"data-l":"Metres"},inp(s,"metres","number","Metres")),el("td",{"data-l":"Stroke"},inp(s,"stroke","text","Stroke")),el("td",{"data-l":"Effort"},el("select",{"aria-label":"Effort",onchange:e=>{s.effort=e.target.value;p.textContent=target(s.effort)}},...options(Object.fromEntries(Object.entries(EFFORT).map(([k,v])=>[k,v[0]])),s.effort))),p,el("td",{"data-l":"Rest (s)"},inp(s,"rest","number","Rest in seconds")),el("td",{"data-l":"Hint"},inp(s,"note","text","Hint")),el("td",{class:"noprint"},el("button",{"aria-label":"Remove step "+(i+1),onclick:()=>{S.splice(i,1);draw()}},"Remove")))}));
  };
  const save=()=>api("workouts/"+id,{method:"PUT",json:{...w,name:name.value,note:note.value,steps:S}});
  draw();
  main.replaceChildren(el("div",{class:"top"},name,el("div",{class:"row"},el("button",{onclick:act(async()=>{if(!confirm(`Delete "${w.name}"?`))return;await api("workouts/"+id,{method:"DELETE"});go("#/train")})},"Delete"),el("button",{onclick:()=>window.engine?Android.print(name.value):print()},"Print"),...(D.settings.experimental?[el("button",{onclick:act(async()=>{await save();if(!confirm("Send this workout to your goggles? This is experimental. Turn the goggles on first."))return;await api("goggles/send/"+id,{method:"POST",json:{}});go("#/goggles")})},"Send to goggles")]:[]),el("button",{onclick:act(async()=>{await save();go("#/play/"+id)})},"Start"),el("button",{class:"p",onclick:act(async()=>{await save();toast("Saved")})},"Save"))),
    el("section",{class:"card"},total,el("div",{class:"scroll"},el("table",{class:"steps"},el("thead",{},el("tr",{},...["Section","Repeats","Metres","Stroke","Effort","Pace /100 m","Rest (s)","Hint",""].map(h=>el("th",{},h)))),body)),
      el("button",{class:"more",onclick:()=>{S.push({...(S.at(-1)||{section:"Main set",reps:4,metres:100,stroke:"freestyle",effort:"steady",rest:20}),note:""});draw()}},"Add step"),field("Note",note)));
}

/* poolside: runs a workout step by step */
let play=null;
function stopPlay(){if(play){clearInterval(play);play=null;window.engine&&Android.awake(false)}}
function beep(n=1){
  if(window.engine)Android.buzz(n*180);
  try{const a=beep.a||(beep.a=new AudioContext());for(let i=0;i<n;i++){const o=a.createOscillator(),g=a.createGain();o.frequency.value=880;g.gain.value=.25;o.connect(g).connect(a.destination);o.start(a.currentTime+i*.25);o.stop(a.currentTime+i*.25+.15)}}catch{}
}
const say=t=>{if(window.engine)Android.say(t);else if(window.speechSynthesis)speechSynthesis.speak(new SpeechSynthesisUtterance(t))};
async function player(main,id){
  const w=(await api("workouts")).saved.find(x=>x.id===+id);if(!w)return go("#/train");
  if(location.hash!=="#/play/"+id)return;
  const reps=w.steps.flatMap(s=>Array.from({length:s.reps},(_,i)=>({s,i}))),total=sum(reps,r=>r.s.metres);
  let at=0,state="ready",since=0,voice=true,called=0;const times=[];
  const big=el("div",{class:"clock",role:"timer"}),title=el("h1"),sub=el("p"),hint=el("p",{class:"sub"}),next=el("p",{class:"sub"}),bar=el("div"),main1=el("button",{class:"p huge"}),skip=el("button",{},"Skip"),mute=el("button",{});
  const goal=s=>D.threshold?D.threshold*EFFORT[s.effort][1]*s.metres/100:null,name=s=>`${s.metres} metres ${s.stroke}, ${EFFORT[s.effort][0].toLowerCase()}`;
  const show=()=>{
    const r=reps[at],done=sum(reps.slice(0,at),x=>x.s.metres);bar.replaceChildren(rope(done/total,"Workout progress"),el("p",{class:"sub"},`${num(done)} of ${num(total)} m`));
    mute.textContent=voice?"Voice on":"Voice off";
    if(!r){stopPlay();title.textContent="Done";sub.textContent=`${num(total)} m. Well swum.`;big.textContent="";hint.textContent=times.length?"Your times: "+times.map(mmss).join(", "):"";next.textContent="";main1.textContent="Mark as done";main1.onclick=act(async()=>{await api("workouts/"+id,{method:"PUT",json:{...w,done:true}});go("#/")});skip.hidden=mute.hidden=true;return}
    const {s,i}=r;title.textContent=`${s.metres} m ${s.stroke}`;sub.textContent=[s.section,s.reps>1?`${i+1} of ${s.reps}`:"",EFFORT[s.effort][0]].filter(Boolean).join(" · ");
    hint.textContent=s.note;const g=goal(s),n=reps[at+1];next.textContent=[g?`Aim for ${mmss(g)}`:"",n?`Next: ${n.s.metres} m ${n.s.stroke}, ${EFFORT[n.s.effort][0].toLowerCase()}`:"Last one"].filter(Boolean).join(" · ");
    main1.textContent={ready:at?"Go":"Start",swim:"At the wall",rest:"Go now"}[state];tick();
  };
  const tick=()=>{
    const t=(Date.now()-since)/1000;
    if(state==="ready")big.textContent="0:00";
    if(state==="swim")big.textContent=mmss(t);
    if(state==="rest"){const left=Math.ceil(called-t);big.textContent=left>0?`Rest ${mmss(left)}`:"Go";if(left<=0)start()}
  };
  const start=()=>{state="swim";since=Date.now();beep(2);show()};
  main1.onclick=()=>{
    if(state==="swim"){const r=reps[at];times.push((Date.now()-since)/1000);at++;beep(1);const n=reps[at];
      if(!n){show();voice&&say("Workout done. Well swum.");return}
      since=Date.now();called=r.s.rest;state=called?"rest":"swim";if(voice)say(`${mmss(times.at(-1)).replace(":"," ")}. Next, ${name(n.s)}.`);show()}
    else{if(!at&&state==="ready"&&voice)say(name(reps[0].s));start()}
  };
  skip.onclick=()=>{at++;state="ready";show()};mute.onclick=()=>{voice=!voice;show()};
  main.replaceChildren(el("div",{class:"play"},el("p",{class:"eyebrow"},w.name),title,sub,big,next,hint,main1,el("div",{class:"row"},skip,mute,el("button",{onclick:()=>go("#/workout/"+id)},"Close")),bar));
  stopPlay();window.engine&&Android.awake(true);play=setInterval(tick,200);show();
}

let poll;
async function gogglesPage(main){
  clearTimeout(poll);
  const j=await api("goggles");if(location.hash!=="#/goggles")return;
  const post=(p,json={})=>act(async()=>{await api("goggles/"+p,{method:"POST",json});gogglesPage(main)}),busy=j.running,d=j.device;
  const confirmBox=el("input",{type:"checkbox"}),sensor=el("input",{type:"checkbox"}),keyText=el("input",{type:"password",autocomplete:"off","aria-label":"Goggles key"});
  const saveKey=(o)=>act(async()=>{await api("goggles/key",{method:"PUT",...o()});await load();gogglesPage(main);toast("Key saved")});
  const rec=el("input",{type:"file",hidden:"",onchange:e=>saveKey(()=>({body:e.target.files[0],headers:{"Content-Type":"application/octet-stream"}}))(e)});
  const reply=v=>act(async()=>{await api("goggles/code",{method:"POST",json:v});gogglesPage(main)});
  const state=j.code?[el("p",{},"Do the goggles show this code?"),el("p",{style:"font-size:32px;font-weight:700;letter-spacing:.12em;margin:8px 0"},j.code),el("div",{class:"row"},el("button",{class:"p",onclick:reply(true)},"Yes, it matches"),el("button",{onclick:reply(false)},"No"))]:busy?[el("p",{},j.step+"…"),...(j.progress!=null?[el("div",{class:"bar"},el("i",{style:`width:${Math.round(j.progress*100)}%`}))]:[])]:j.error?[el("p",{class:"err"},j.error)]:j.message?[el("p",{},j.message)]:[];
  if(!$("gstate")||!busy)main.replaceChildren(el("h1",{style:"margin-bottom:18px"},"Goggles"),el("div",{class:"stack"},
    card("Copy swims",window.engine?"Turn the goggles on and keep them close. Force-stop the FORM app first, so the two do not talk to them at once.":"Turn the goggles on, keep them close, and turn off Bluetooth on your phone.",...(d?[el("p",{class:"sub"},["Last seen: "+(d.serial||"goggles"),d.battery?`battery ${d.battery}%`:"",d.firmware?"firmware "+d.firmware:""].filter(Boolean).join(", "))]:[]),
      el("label",{class:"c"},sensor,"Also copy raw sensor files, if there are any"),el("label",{class:"c"},confirmBox,el("span",{},"Tell the goggles the swims arrived",el("span",{class:"sub",style:"display:block"},"They may then delete them, and the FORM app will never get them. Leave this off if you use both."))),
      el("div",{class:"row",style:"margin-top:14px"},el("button",{class:"p",disabled:busy||!D.has_key?"":null,onclick:e=>post("sync",{confirm:confirmBox.checked,sensor:sensor.checked})(e)},"Copy swims"),el("button",{disabled:busy?"":null,onclick:post("check")},"Test connection")),
      el("div",{id:"gstate",role:"status",style:"margin-top:14px"},...state)),
    card("Your own screens","Choose what the goggles show while you swim, turn and rest, and name each screen.",el("div",{style:"margin-top:14px"},el("button",{onclick:()=>go("#/menu")},"Design screens"))),
    window.engine?card("Pairing","If this phone already works with the FORM app, there is nothing to do. Otherwise Android asks you to compare a code the first time you copy."):card("Pair this computer","Needed once. Keep the goggles on and close: they show a code to compare. They may forget your phone. If that happens, pair it again in the FORM app.",el("div",{style:"margin-top:14px"},el("button",{disabled:busy?"":null,onclick:e=>{if(confirm("Pair with the goggles? Your phone may need to be paired again."))post("pair")(e)}},"Pair"))),
    card("Goggles key",D.has_key?"Saved. You only need this again if you change your FORM account.":"The goggles ask for a short key that belongs to you. The easy way: on a computer that already has it, save a backup in LaneLog's Settings and add that file here. Otherwise LaneLog can find it in a Bluetooth recording of your own phone syncing (Android: Bluetooth HCI snoop log, then a bug report).",
      el("div",{class:"row",style:"margin-top:14px"},rec,el("button",{onclick:()=>rec.click()},"Find it in a recording"),keyText,el("button",{onclick:saveKey(()=>({body:keyText.value,headers:{"Content-Type":"text/plain"}}))},"Save key")))));
  else if(!j.code||!$("gstate").textContent.includes(j.code))$("gstate").replaceChildren(...state);
  if(busy)poll=setTimeout(async()=>{await gogglesPage(main);},700);
  else if(gogglesPage.was)load();
  gogglesPage.was=busy;
}

/* the owner's own screens for the goggles */
const KIND={pool:"Pool",open:"Open water",watch:"With GPS watch",spa:"Swim spa"},PLACE={pool:1,open:2,watch:4,spa:8};
const PARTS={swim:["While swimming","Hidden while you swim"],turn:["At each turn","Hidden at turns"],rest:["While resting","Hidden while you rest"]};
async function menuPage(main){
  const v=await api("screens");if(location.hash!=="#/menu")return;
  const M=v.menu,by=Object.fromEntries(v.metrics.map(m=>[m.key,m])),box=el("div",{class:"stack"});let kind="pool",open=0,dirty=false;
  clearInterval(menuPage.timer);
  const touch=()=>{dirty=true;state.textContent="Not saved yet"},state=el("span",{class:"sub",role:"status"});
  const save=async()=>{await api("screens",{method:"PUT",json:M});dirty=false;state.textContent="Saved"};
  /* the choices that make sense for this kind of swim and moment */
  const choose=(value,part,label,empty,set)=>{const groups={};for(const m of v.metrics)if(m.places&PLACE[kind]&&(!(m.places&16)||part==="rest"))(groups[m.group]??=[]).push(m);
    return el("select",{"aria-label":label,onchange:e=>{set(e.target.value);touch();draw()}},el("option",{value:""},empty),...Object.entries(groups).map(([g,a])=>el("optgroup",{label:g},...a.map(m=>el("option",{value:m.key,selected:m.key===value?"":null},m.label)))))};
  /* a rough picture; the goggles choose their own letters and layout */
  const lens=(p,part)=>{const turns=p.bottom.map(k=>by[k]),low=el("span",{},turns[0]?.example||"");low.dataset.turns=JSON.stringify(turns.map(t=>t.example));low.dataset.sec=p.seconds;
    return el("div",{class:"lens"+(p.shown?"":" dark"),role:"img","aria-label":p.shown?"Preview: "+[...p.top,...p.bottom].map(k=>by[k].label).join(", "):PARTS[part][1]},...(p.shown?[el("b",{},by[p.top[0]]?.example||""),low]:[]))};
  const partCard=(s,part)=>{const p=s[part];if(!p)return "";
    const secs=el("select",{"aria-label":part==="turn"?"Seconds on screen":"Seconds per number",onchange:e=>{p.seconds=+e.target.value;touch();draw()}},...options(Object.fromEntries([1,2,3,4,5,6,7,8,9,10].map(n=>[n,n+" s"])),String(p.seconds)));
    return el("div",{class:"part"},el("div",{class:"parthead"},el("b",{},PARTS[part][0]),el("label",{class:"c"},el("input",{type:"checkbox",checked:p.shown?"":null,onchange:e=>{p.shown=e.target.checked;touch();draw()}}),"Show")),lens(p,part),
      ...(p.shown?[field("Top",choose(p.top[0],part,"Top","Nothing",x=>p.top=x?[x]:[])),
        field(p.bottom.length>1?"Bottom, taking turns":"Bottom",el("span",{class:"picks"},...[...p.bottom,...(p.bottom.length<3?[""]:[])].map((k,i)=>choose(k,part,"Bottom "+(i+1),k?"Remove":i?"Add another":"Nothing",x=>{x?p.bottom[i]=x:p.bottom.splice(i,1)})))),
        ...(part==="turn"||p.bottom.length>1?[field(part==="turn"?"Seconds on screen":"Seconds per number",secs)]:[])]:[]))};
  const move=(i,by)=>{const L=M[kind];[L[i],L[i+by]]=[L[i+by],L[i]];open=i+by;touch();draw()};
  const entry=(s,i)=>{const L=M[kind],shown=open===i;
    const head=el("button",{class:"entry","aria-expanded":String(shown),onclick:()=>{open=shown?-1:i;draw()}},el("i",{},i+1),el("b",{},s.name||"No name"),el("span",{},s.swim?.shown?[...s.swim.top,...s.swim.bottom].map(k=>by[k].label).join(", "):"Blank while swimming"));
    if(!shown)return el("section",{class:"card screen"},head);
    return el("section",{class:"card screen"},head,
      field("Name on the goggles (10 letters or digits)",el("input",{value:s.name,maxlength:10,pattern:"[A-Za-z0-9 ]+",autocomplete:"off",oninput:e=>{const c=e.target.value.normalize("NFD").replace(/[^A-Za-z0-9 ]/g,"");if(c!==e.target.value)e.target.value=c;s.name=c;head.querySelector("b").textContent=c||"No name";touch()}})),
      el("div",{class:"parts"},partCard(s,"swim"),partCard(s,"turn"),partCard(s,"rest")),
      ...(s.rest?[el("label",{class:"c"},el("input",{type:"checkbox",checked:s.finish_time?"":null,onchange:e=>{s.finish_time=e.target.checked;touch()}}),"Show the finish time after each interval")]:[]),
      el("label",{class:"c"},el("input",{type:"checkbox",checked:s.heart?"":null,onchange:e=>{s.heart=e.target.checked;touch()}}),"Always show heart rate, on goggles that measure it"),
      el("div",{class:"row",style:"margin-top:14px"},el("button",{disabled:i?null:"",onclick:()=>move(i,-1)},"Move up"),el("button",{disabled:i<L.length-1?null:"",onclick:()=>move(i,1)},"Move down"),el("button",{disabled:L.length>1?null:"",onclick:()=>{if(confirm(`Remove "${s.name}"?`)){L.splice(i,1);open=-1;touch();draw()}}},"Remove")))};
  const add=s=>{M[kind].push(structuredClone(s));open=M[kind].length-1;touch();draw()};
  const draw=()=>{const L=M[kind],full=L.length>=v.most;
    box.replaceChildren(el("div",{class:"row tabs",role:"group","aria-label":"Kind of swim"},...Object.entries(KIND).map(([k,l])=>el("button",{"aria-pressed":String(k===kind),onclick:()=>{kind=k;open=0;draw()}},l))),
      ...L.map(entry),
      full?el("p",{class:"sub"},`That is the most: ${v.most} screens for each kind of swim.`):el("section",{class:"card"},el("h2",{},"Add a screen"),el("div",{class:"row",style:"margin-top:10px"},...(kind==="pool"?v.ideas:v.standard[kind]).map(s=>el("button",{onclick:()=>add(s)},s.name)))))};
  const send=act(async()=>{await save();if(!confirm("Replace the screens on your goggles with these? The next sync with the FORM app may put FORM's own back. Turn the goggles on first."))return;await api("goggles/screens",{method:"POST",json:{}});go("#/goggles")});
  draw();
  main.replaceChildren(el("div",{class:"top"},el("h1",{},"Goggles screens"),el("div",{class:"row"},state,el("button",{onclick:act(save)},"Save"),el("button",{class:"p",onclick:send},"Send to goggles"))),
    el("p",{class:"sub",style:"margin-bottom:16px"},"These show during a swim, not in the goggles' start menu. The first one appears when you start; press the rear button for the next. The goggles draw everything, so they can only show these numbers and your names."),box,
    el("div",{class:"row",style:"margin-top:16px"},el("button",{onclick:()=>{if(confirm("Start again with LaneLog's standard screens?")){Object.assign(M,structuredClone(v.standard));open=0;touch();draw()}}},"Start again")));
  let n=0;menuPage.timer=setInterval(()=>{if(location.hash!=="#/menu"){clearInterval(menuPage.timer);if(dirty)save().then(()=>toast("Screens saved")).catch(e=>toast("Screens not saved: "+e.message));return}
    n++;for(const e of document.querySelectorAll(".lens span")){const t=JSON.parse(e.dataset.turns);if(t.length>1)e.textContent=t[Math.floor(n/e.dataset.sec)%t.length]}},1000);
}

function settings(main){
  const s=D.settings,exp=el("input",{type:"checkbox",checked:s.experimental?"":null}),goal=el("input",{type:"number",min:0,step:.5,value:s.weekly_goal_m?s.weekly_goal_m/1000:""}),hr=el("input",{type:"number",min:100,max:240,value:s.max_hr??""}),th=el("input",{placeholder:"m:ss",value:s.threshold?mmss(s.threshold):"",style:"width:110px"});
  main.replaceChildren(el("h1",{style:"margin-bottom:18px"},"Settings"),el("section",{class:"card"},field("Weekly goal (km)",goal),field("Maximum heart rate",hr),field("Threshold pace per 100 m",th),
    el("p",{class:"sub"},D.estimate?`Leave empty to use ${mmss(D.estimate)}, worked out from your best 200 m and 400 m.`:"Leave empty to work it out from your best 200 m and 400 m."),
    el("label",{class:"c"},exp,el("span",{},"Let me send workouts to my goggles (experimental)",el("span",{class:"sub",style:"display:block"},"The format was worked out from recordings. Your goggles decide whether they show it: FORM sells workouts on the goggles as part of Premium, and LaneLog does not get around that."))),
    el("div",{style:"margin-top:16px"},el("button",{class:"p",onclick:act(async()=>{const t=th.value.trim(),m=t.match(/^(\d{1,2}):(\d{2})$/);if(t&&!m)throw new Error("Write the pace as minutes:seconds, for example 1:55");await api("settings",{method:"PUT",json:{weekly_goal_m:goal.value?goal.value*1000:null,max_hr:hr.value?+hr.value:null,threshold:m?m[1]*60+ +m[2]:null,experimental:exp.checked}});await load();settings(main);toast("Saved")})},"Save"))),
    card("Your data","A backup holds every swim, note and workout, and your goggles key. Use it to move between computer and phone. Keep it private.",el("div",{class:"row",style:"margin-top:14px"},fileLink("backup","Save backup"),importer())),
    card("About LaneLog "+D.version,"LaneLog is free, open source and works offline. It is not made or endorsed by FORM.",el("p",{class:"sub"},el("a",{href:"/licences.txt"},"Open source licences")," · github.com/TomasUribe/lanelog")));
}

const PAGES=[["","Today",today,"today"],["swims","Swims",list,"swims"],["train","Train",workouts,"train"],["progress","Progress",overview,"progress"],["goggles","Goggles",gogglesPage,"goggles"],["settings","Settings",settings,"settings"]];
async function route(){
  const [,p="",id]=location.hash.split("/"),main=$("main");$("tip").hidden=true;clearTimeout(poll);stopPlay();
  const tab=p==="swim"?"swims":p==="workout"||p==="play"?"train":p==="menu"?"goggles":p,page=PAGES.find(x=>x[0]===tab)||PAGES[0];
  $("nav").replaceChildren(...PAGES.map(([k,l,,i])=>el("a",{href:"#/"+k,class:k==="settings"?"gear":"","aria-label":l,"aria-current":k===page[0]?"page":null},icon(i),el("span",{},l))));
  document.title=(p==="menu"?"Goggles screens":page[1])+" – LaneLog";
  try{await(p==="swim"?detail(main,decodeURIComponent(id)):p==="workout"?editor(main,id):p==="play"?player(main,id):p==="menu"?menuPage(main):page[2](main))}catch(e){main.replaceChildren(el("div",{class:"empty err"},e.message))}
}
addEventListener("hashchange",()=>{route();scrollTo(0,0)});
let width=innerWidth,resizing;addEventListener("resize",()=>{if(innerWidth!==width){width=innerWidth;clearTimeout(resizing);resizing=setTimeout(()=>{if(/progress|swim\//.test(location.hash))route()},150)}});
(window.engine?engine.ready:Promise.resolve()).then(load).then(route).catch(e=>$("main").replaceChildren(el("div",{class:"empty err"},e.message)));
