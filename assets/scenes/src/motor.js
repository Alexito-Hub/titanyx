import * as T from './three.module.js'; export {T};
export const R=a=>a*Math.PI/180;
let seed=7; export const rnd=()=>{seed=(seed*16807)%2147483647;return seed/2147483647}; export const reseed=s=>{seed=s};
const M=new Map();
export function mat(k,color='#888',rough=.45,o={}){ if(M.has(k))return M.get(k);
  const m=new T.MeshPhysicalMaterial({color,roughness:rough,metalness:o.metal||0,clearcoat:o.coat||0,clearcoatRoughness:.12,flatShading:!!o.flat,side:o.two?2:0,map:o.map||null});
  if(o.emit){m.emissive=new T.Color(o.ecol||color);m.emissiveIntensity=o.emit;if(o.map)m.emissiveMap=o.map;}
  if(o.env!==undefined)m.envMapIntensity=o.env; M.set(k,m); return m }
export let S; export const setScene=s=>{S=s};
function put(g,m,loc,rot=[0,0,0],par){const o=new T.Mesh(g,m);o.position.set(...loc);o.rotation.set(...rot.map(R),'ZYX');o.castShadow=!m.emissiveIntensity||m.emissiveIntensity<=1||!m.emissive.getHex();o.receiveShadow=true;(par||S).add(o);return o}
export function box(loc,[a,b,c],m,r=.02,rot,par,seg=4){r=Math.min(r,a/2-1e-4,b/2-1e-4,c/2-1e-4);
  if(r<=.0005)return put(new T.BoxGeometry(a,b,c),m,loc,rot,par);
  const n=seg*2+1;let g=new T.BoxGeometry(1,1,1,n,n,n).toNonIndexed();const p=g.attributes.position,N=g.attributes.normal,h=.5/n,B=[a/2-r,b/2-r,c/2-r];
  for(let i=0;i<p.count;i++){const v=[p.getX(i),p.getY(i),p.getZ(i)],s=v.map(Math.sign);const q=new T.Vector3(...v.map((x,k)=>x-s[k]*h)).normalize();p.setXYZ(i,B[0]*s[0]+q.x*r,B[1]*s[1]+q.y*r,B[2]*s[2]+q.z*r);N.setXYZ(i,q.x,q.y,q.z)}
  return put(g,m,loc,rot,par)}
export function cyl(loc,r,d,m,bev=0,rot,par,r2=r,v=72){const P=[],b=Math.min(bev,d/2,r),q=5;P.push(new T.Vector2(0,-d/2));
  if(b){for(let i=0;i<=q;i++){const t=Math.PI/2*i/q;P.push(new T.Vector2(r-b+b*Math.sin(t),-d/2+b-b*Math.cos(t)))}for(let i=0;i<=q;i++){const t=Math.PI/2*i/q;P.push(new T.Vector2(r2-b+b*Math.cos(t),d/2-b+b*Math.sin(t)))}P.push(new T.Vector2(0,d/2));
    const g=new T.LatheGeometry(P,v);g.rotateX(Math.PI/2);return put(g,m,loc,rot,par)}
  const g=new T.CylinderGeometry(r2,r,d,v);g.rotateX(Math.PI/2);return put(g,m,loc,rot,par)}
export const sph=(loc,r,m,par,sc=[1,1,1],sub)=>{const o=put(sub===undefined?new T.SphereGeometry(r,48,28):new T.IcosahedronGeometry(r,sub),m,loc,undefined,par);o.scale.set(...sc);return o};
export function poly(pts,d,m,loc=[0,0,0],bev=.02,par,rot){const s=new T.Shape(pts.map(p=>new T.Vector2(...p)));const g=new T.ExtrudeGeometry(s,{depth:d-2*bev,bevelEnabled:bev>0,bevelSize:bev,bevelThickness:bev,bevelSegments:4,bevelOffset:-bev,curveSegments:20});g.translate(0,0,-(d-2*bev)/2);
  g.applyMatrix4(new T.Matrix4().makeBasis(new T.Vector3(0,1,0),new T.Vector3(0,0,1),new T.Vector3(1,0,0)));return put(g,m,loc,rot,par)}
export const tube=(pts,r,m,par)=>put(new T.TubeGeometry(new T.CatmullRomCurve3(pts.map(p=>new T.Vector3(...p))),90,r,12),m,[0,0,0],undefined,par);
export const mesh=(g,m,loc=[0,0,0],rot,par)=>put(g,m,loc,rot,par);
export const grp=(loc=[0,0,0],rot=[0,0,0],par)=>{const g=new T.Group();g.position.set(...loc);g.rotation.set(...rot.map(R),'ZYX');(par||S).add(g);return g};
export function tex(w,h,draw,srgb=true){const c=document.createElement('canvas');c.width=w;c.height=h;draw(c.getContext('2d'),w,h);const t=new T.CanvasTexture(c);t.anisotropy=8;if(srgb)t.colorSpace=T.SRGBColorSpace;return t}
export const L=[];
/** Luz de área: cada pasada la muestrea en un punto distinto. */
export function area(loc,to,col,pow,[a,b]=[2,2],o={}){const l=new T.SpotLight(col,pow,0,R(o.ang||52),.9,2);l.castShadow=o.shadow!==false;l.shadow.mapSize.set(o.sm||1536,o.sm||1536);l.shadow.bias=-.0004;l.shadow.normalBias=.02;l.shadow.camera.near=.3;l.shadow.camera.far=o.far||40;S.add(l,l.target);l.target.position.set(...to);
  const p=new T.Vector3(...loc),d=new T.Vector3(...to).sub(p).normalize(),u=new T.Vector3().crossVectors(d,Math.abs(d.z)>.95?new T.Vector3(0,1,0):new T.Vector3(0,0,1)).normalize(),v=new T.Vector3().crossVectors(u,d);L.push(()=>l.position.copy(p).addScaledVector(u,(Math.random()-.5)*a).addScaledVector(v,(Math.random()-.5)*b));return l}
/** Tubo luminoso: ilumina desde puntos al azar de su recorrido. */
export function glow(list,col,pow,n=2,dist=0){for(let i=0;i<n;i++){const l=new T.PointLight(col,pow/n,dist,2);S.add(l);L.push(()=>{const [a,b]=list[Math.floor(Math.random()*list.length)],t=Math.random();l.position.set(a[0]+(b[0]-a[0])*t,a[1]+(b[1]-a[1])*t,a[2]+(b[2]-a[2])*t)})}}
/** Cielo: una luz lejana desde una dirección al azar; al acumular da oclusión ambiental. */
export function sky(col,pow,size=8,at=[0,0,1]){const l=new T.DirectionalLight(col,pow);l.castShadow=true;l.shadow.mapSize.set(1024,1024);const c=l.shadow.camera;c.left=c.bottom=-size;c.right=c.top=size;c.near=.1;c.far=size*5;l.shadow.normalBias=.03;S.add(l,l.target);l.target.position.set(...at);L.push(()=>{const z=.12+.88*Math.random(),a=Math.random()*6.283,r=Math.sqrt(1-z*z);l.position.set(at[0]+Math.cos(a)*r*size*2,at[1]+Math.sin(a)*r*size*2,at[2]+z*size*2)})}
export async function render({W,H,cam,to,fov=30,ortho,shift=[0,0],n=64,floor,env,dof,fstop=.03,name}){
  const cv=document.createElement('canvas');const re=new T.WebGLRenderer({canvas:cv,antialias:false,powerPreference:'high-performance'});re.setSize(W,H,false);re.shadowMap.enabled=true;re.shadowMap.type=T.PCFShadowMap;re.toneMapping=T.NoToneMapping;re.outputColorSpace=T.LinearSRGBColorSpace;re.localClippingEnabled=true;
  const as=W/H;const c=ortho?new T.OrthographicCamera(-ortho*as/2,ortho*as/2,ortho/2,-ortho/2,.1,200):new T.PerspectiveCamera(fov,as,.1,400);c.up.set(0,0,1);const P=new T.Vector3(...cam),Q=new T.Vector3(...to);c.position.copy(P);c.lookAt(Q);
  const rt=()=>new T.WebGLRenderTarget(W,H,{type:T.HalfFloatType,samples:0});const fr=rt();let A=new T.WebGLRenderTarget(W,H,{type:T.FloatType,minFilter:T.NearestFilter,magFilter:T.NearestFilter}),B=A.clone();
  if(env){const cc=new T.CubeCamera(.1,100,new T.WebGLCubeRenderTarget(512,{type:T.HalfFloatType,generateMipmaps:true,minFilter:T.LinearMipmapLinearFilter}));cc.position.set(...env.at);S.add(cc);(env.hide||[]).forEach(o=>o.visible=false);L.forEach(f=>f());cc.update(re,S);(env.hide||[]).forEach(o=>o.visible=true);const pm=new T.PMREMGenerator(re);S.environment=pm.fromCubemap(cc.renderTarget.texture).texture;S.environmentIntensity=env.k||1}
  const quad=new T.Scene(),qc=new T.OrthographicCamera(-1,1,1,-1,0,1),qm=new T.ShaderMaterial({uniforms:{a:{value:null},b:{value:null},k:{value:0}},vertexShader:'varying vec2 u;void main(){u=uv;gl_Position=vec4(position.xy,0.,1.);}',fragmentShader:'uniform sampler2D a,b;uniform float k;varying vec2 u;void main(){gl_FragColor=vec4(mix(texture2D(a,u).rgb,min(texture2D(b,u).rgb,vec3(60.)),k),1.);}',depthTest:false,depthWrite:false});quad.add(new T.Mesh(new T.PlaneGeometry(2,2),qm));
  let mr,mc;const cut=new T.Plane(new T.Vector3(0,0,-1),0.0);
  if(floor){mr=rt();const f=floor.mesh,m=f.material;m.onBeforeCompile=s=>{Object.assign(s.uniforms,floor.u={rx:{value:mr.texture},rv:{value:new T.Vector2(W,H)},sd:{value:0},ro:{value:floor.rough||.03},rk:{value:floor.k||1}});
    s.fragmentShader='uniform sampler2D rx;uniform vec2 rv;uniform float sd,ro,rk;varying vec3 vW;\nfloat hh(vec2 p){return fract(sin(dot(p,vec2(12.9898,78.233))+sd)*43758.5453);}\nfloat vn(vec2 p){vec2 i=floor(p),f=fract(p);f=f*f*(3.-2.*f);vec4 q=fract(sin(vec4(dot(i,vec2(127.1,311.7)),dot(i+vec2(1,0),vec2(127.1,311.7)),dot(i+vec2(0,1),vec2(127.1,311.7)),dot(i+1.,vec2(127.1,311.7))))*43758.5453);return mix(mix(q.x,q.y,f.x),mix(q.z,q.w,f.x),f.y);}\n'+s.fragmentShader.replace('#include <opaque_fragment>',`
      float w=vn(vW.xy*.9)*.55+vn(vW.xy*2.3)*.3+vn(vW.xy*6.)*.15; float dry=smoothstep(.40,.66,w); float rr=mix(ro*.18,ro*1.6,dry);
      vec2 g=gl_FragCoord.xy; float r1=sqrt(-2.*log(max(hh(g),1e-4))),r2=6.2831*hh(g+17.3); vec2 of=r1*vec2(cos(r2)*.55,sin(r2)*1.5)*rr+ (vec2(vn(vW.xy*22.),vn(vW.xy*22.+9.))-.5)*.006*(1.-dry);
      vec3 ref=texture2D(rx,clamp(g/rv+of,vec2(.001),vec2(.999))).rgb; float fz=.05+.95*pow(1.-saturate(dot(normalize(vViewPosition),normal)),4.2);
      outgoingLight+=min(ref,vec3(14.))*fz*rk*mix(1.25,.5,dry);\n#include <opaque_fragment>`);
    s.vertexShader='varying vec3 vW;\n'+s.vertexShader.replace('#include <begin_vertex>','#include <begin_vertex>\n vW=(modelMatrix*vec4(position,1.)).xyz;')}}
  const X=new T.Vector3(),Y=new T.Vector3(),Z=new T.Vector3();c.updateMatrixWorld();c.matrixWorld.extractBasis(X,Y,Z);const hal=(i,b)=>{let f=1,r=0;while(i){f/=b;r+=f*(i%b);i=Math.floor(i/b)}return r};
  for(let i=0;i<n;i++){L.forEach(f=>f());c.setViewOffset(W,H,hal(i+1,2)-.5+shift[0]*W,hal(i+1,3)-.5+shift[1]*H,W,H);c.position.copy(P);
    if(dof){const a=hal(i+1,5)*6.283,r=Math.sqrt(hal(i+1,7))*fstop*dof;c.position.addScaledVector(X,Math.cos(a)*r).addScaledVector(Y,Math.sin(a)*r);const F=P.clone().add(Q.clone().sub(P).normalize().multiplyScalar(dof));c.lookAt(F)}
    c.updateMatrixWorld();
    if(floor){floor.mesh.visible=false;S.scale.z=-1;S.updateMatrixWorld(true);re.clippingPlanes=[cut];re.setRenderTarget(mr);re.clear();re.render(S,c);re.clippingPlanes=[];S.scale.z=1;S.updateMatrixWorld(true);floor.mesh.visible=true;if(floor.u)floor.u.sd.value=i*1.618%50}
    re.setRenderTarget(fr);re.clear();re.render(S,c);qm.uniforms.a.value=A.texture;qm.uniforms.b.value=fr.texture;qm.uniforms.k.value=1/(i+1);re.setRenderTarget(B);re.render(quad,qc);[A,B]=[B,A];if(i%8===7){re.getContext().finish();await new Promise(r=>setTimeout(r,4))}}
  const px=new Float32Array(W*H*4);re.readRenderTargetPixels(A,0,0,W,H,px);await fetch('/out?w='+W+'&h='+H+'&name='+name,{method:'POST',body:px.buffer})}

export function sun(dir,to,col,pow,size=14,soft=.6){const l=new T.DirectionalLight(col,pow);l.castShadow=true;l.shadow.mapSize.set(2048,2048);const c=l.shadow.camera;c.left=c.bottom=-size;c.right=c.top=size;c.near=.1;c.far=160;l.shadow.normalBias=.04;l.shadow.bias=-.0003;S.add(l,l.target);l.target.position.set(...to);const d=new T.Vector3(...dir).normalize();L.push(()=>l.position.set(to[0]+d.x*70+(Math.random()-.5)*soft*6,to[1]+d.y*70+(Math.random()-.5)*soft*6,to[2]+d.z*70+(Math.random()-.5)*soft*6));return l}
const H=(x,y)=>{const s=Math.sin(x*127.1+y*311.7)*43758.5453;return s-Math.floor(s)};
export const vn=(x,y)=>{const i=Math.floor(x),j=Math.floor(y);let f=x-i,g=y-j;f=f*f*(3-2*f);g=g*g*(3-2*g);const a=H(i,j),b=H(i+1,j),c=H(i,j+1),d=H(i+1,j+1);return a+(b-a)*f+(c-a)*g+(a-b-c+d)*f*g};
export const fbm=(x,y,o=5)=>{let a=.5,s=0;for(let i=0;i<o;i++){s+=a*vn(x,y);x=x*2.03+7.1;y=y*2.03+3.7;a*=.5}return s};
export const ridge=(x,y,o=5)=>{let a=.5,s=0;for(let i=0;i<o;i++){s+=a*(1-Math.abs(vn(x,y)*2-1));x=x*2.07+5.3;y=y*2.07+9.1;a*=.5}return s};
export function terrain([x0,x1,y0,y1],[nx,ny],f,col,o={}){let g=new T.PlaneGeometry(x1-x0,y1-y0,nx,ny);g.translate((x0+x1)/2,(y0+y1)/2,0);const p=g.attributes.position;for(let i=0;i<p.count;i++)p.setZ(i,f(p.getX(i),p.getY(i)));if(o.flat!==false)g=g.toNonIndexed();g.computeVertexNormals();const q=g.attributes.position,n=g.attributes.normal,C=new Float32Array(q.count*3),c=new T.Color();
  const st=o.flat!==false?3:1;for(let i=0;i<q.count;i+=st){let x=0,y=0,z=0;for(let k=0;k<st;k++){x+=q.getX(i+k);y+=q.getY(i+k);z+=q.getZ(i+k)}c.set(col(x/st,y/st,z/st,n.getZ(i)));for(let k=0;k<st;k++)C.set([c.r,c.g,c.b],(i+k)*3)}
  g.setAttribute('color',new T.BufferAttribute(C,3));const m=new T.Mesh(g,new T.MeshStandardMaterial({vertexColors:true,roughness:o.rough??.9,metalness:0}));m.receiveShadow=true;m.castShadow=o.cast!==false;S.add(m);return m}
let puff;export function humo(list,col,op=.3,add=false){puff??=tex(256,256,(c,w,h)=>{const G=c.createRadialGradient(w/2,h/2,0,w/2,h/2,w/2);G.addColorStop(0,'rgba(255,255,255,1)');G.addColorStop(.35,'rgba(255,255,255,.55)');G.addColorStop(1,'rgba(255,255,255,0)');c.fillStyle=G;c.fillRect(0,0,w,h)});
  const c=new T.Color(col);if(add)c.multiplyScalar(add);for(const [x,y,z,s,k=1] of list){const m=new T.SpriteMaterial({map:puff,color:c,transparent:true,opacity:op*k,depthWrite:false,blending:add?T.AdditiveBlending:T.NormalBlending,fog:!add});const o=new T.Sprite(m);o.position.set(x,y,z);o.scale.set(s*1.5,s,1);S.add(o)}}
export function cielo(stops,k=1,extra){S.background=tex(64,1024,(c,w,h)=>{const G=c.createLinearGradient(0,0,0,h);stops.forEach(([t,v])=>G.addColorStop(t,v));c.fillStyle=G;c.fillRect(0,0,w,h);extra&&extra(c,w,h)});S.backgroundIntensity=k}
export const letrero=(txt,col,{w=1024,h=256,font='900 170px Arial Black',bg='rgba(0,0,0,0)',borde}={})=>tex(w,h,c=>{c.fillStyle=bg;c.fillRect(0,0,w,h);if(borde){c.strokeStyle=borde;c.lineWidth=14;c.strokeRect(18,18,w-36,h-36)}c.fillStyle=col;c.font=font;c.textAlign='center';c.textBaseline='middle';c.fillText(txt,w/2,h/2+8)});
export function plano(w,h,m,loc,rot,par){const g=new T.PlaneGeometry(w,h);g.rotateX(Math.PI/2);const o=put(g,m,loc,rot,par);o.castShadow=false;return o}
