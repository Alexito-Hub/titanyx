import {T,S,setScene,mat,box,cyl,grp,area,glow,sky,render,R,mesh} from './motor.js'; import {MAQ} from './maquinas.js';
export default async function({cual='disco',fmt='pc',q=1,n=64}){const sc=new T.Scene();setScene(sc);
  const [a,b]={arcade:['#FF2A1F','#FF9A2E'],cartucho:['#7A3DFF','#FF4FC3'],disco:['#FF5A1A','#FFB04A'],torre:['#0F55FF','#1FD0FF'],cubo:['#00B877','#A6FF3D'],buzon:['#FF1F4B','#FF8FA8'],bolsillo:['#3A3DFF','#FFB021'],vela:['#19B8FF','#D8F4FF'],arco:['#FF2A6A','#8A3DFF'],corte:['#1F5BFF','#5AF0FF']}[cual];
  const fl=mesh(new T.PlaneGeometry(60,60),new T.MeshPhysicalMaterial({color:'#101116',roughness:.6}));fl.castShadow=false;
  const con=mat('muro','#1B1D24',.75),st=mat('acero','#20232B',.45,{metal:.6});box([0,9,5],[40,.3,14],con,0);for(let i=-9;i<=9;i++)box([i*1.55,8.75,5],[.2,.3,14],st,.03);
  for(const s of[-1,1]){box([s*8.6,0,5],[.3,26,14],con,0);for(let k=0;k<7;k++)box([s*8.1,7.4-k*3.2,5],[.6,.55,14],st,.04)}box([0,0,8.2],[40,40,.2],con,0);
  const e1=mat('n1',a,.3,{emit:11}),e2=mat('n2',b,.3,{emit:7}),seg=[],seg2=[];
  for(const s of[-1,1]){box([s*5.2,8.5,2.9],[.09,.06,5.8],e1,.01);box([s*2.6,8.5,5.8],[5.29,.06,.09],e1,.01);seg.push([[s*5.2,8.3,.2],[s*5.2,8.3,5.8]],[[0,8.3,5.8],[s*5.2,8.3,5.8]]);
    for(let k=0;k<2;k++){box([s*(2.6+k*2.6),1.0,7.9],[.14,13,.08],k?e1:e2,.01);seg2.push([[s*(2.6+k*2.6),-5,7.7],[s*(2.6+k*2.6),7,7.7]])}for(let k=0;k<5;k++){box([s*7.92,5.8-k*3.2,1.0],[.05,2.0,.07],e1,.01);seg.push([[s*7.7,4.8-k*3.2,1],[s*7.7,6.8-k*3.2,1]])}}
  cyl([0,0,.05],3.55,.12,mat('plato','#16181F',.25,{metal:.6,coat:.6}),.03,undefined,undefined,3.55,140);const ring=mesh(new T.TorusGeometry(3.58,.022,12,200),e1,[0,0,.06]);
  const [g,h]=MAQ[cual]();const k={arcade:1.15,cartucho:1.36,disco:1.36,torre:1.15,cubo:1.42,buzon:1.4,bolsillo:1.35,vela:1.3,arco:1.36,corte:1.45}[cual];g.scale.setScalar(k);g.position.z=.11;g.rotation.z=R({arcade:-30,cartucho:-26,disco:-26,torre:-34,cubo:-32,buzon:-26,bolsillo:-20,vela:-32,arco:-26,corte:-26}[cual]);const H=h*k;
  area([-3.6,-5.6,6.6],[0,0,H*.4],'#FFF1E0',330,[2.6,2.6]);area([5.6,2.4,4.2],[0,0,H*.5],a,520,[1.4,3.2]);area([-5.6,2.8,3.6],[0,0,H*.5],b,170,[1.4,3.2]);
  glow(seg,a,150,3);glow(seg2,b,130,2);sky('#8FA0C8',.10,9);
  const W=Math.round((fmt==='pc'?1920:900)*q),HH=Math.round((fmt==='pc'?960:1948)*q);
  const c=fmt==='pc'?{cam:[1.2,-12.2,2.5],to:[-1.9,0,1.55],fov:29}:{cam:[.6,-19,3.9],to:[0,0,.35],fov:36};
  await render({W,H:HH,...c,n,floor:{mesh:fl,rough:.028,k:1.0},env:{at:[0,0,1.4],hide:[g,fl],k:1.15}})}
