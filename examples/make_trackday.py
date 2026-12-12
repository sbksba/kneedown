import json, math, random, sys
random.seed(7)
gj = json.load(open(sys.argv[1]))
geom = gj["features"][0]["geometry"] if "features" in gj else gj.get("geometry", gj)
pts = geom["coordinates"]
lat0 = sum(p[1] for p in pts)/len(pts); k = math.cos(math.radians(lat0)); R=6371000
xy = [((p[0]-pts[0][0])*math.pi/180*R*k, (p[1]-pts[0][1])*math.pi/180*R) for p in pts]
if xy[0] != xy[-1]: xy.append(xy[0])
cum=[0]
for a,b in zip(xy,xy[1:]): cum.append(cum[-1]+math.dist(a,b))
L=cum[-1]
def at(s):
    s%=L
    i=max(0,min(len(cum)-2, next(j for j in range(1,len(cum)) if cum[j]>=s)-1))
    f=(s-cum[i])/max(cum[i+1]-cum[i],1e-9)
    return (xy[i][0]+(xy[i+1][0]-xy[i][0])*f, xy[i][1]+(xy[i+1][1]-xy[i][1])*f)
def heading(s):
    a=at(s-15); b=at(s+15); return math.atan2(b[1]-a[1], b[0]-a[0])
# speed profile from curvature
N=int(L/5)
curv=[]
for j in range(N):
    s=j*5; d=heading(s+10)-heading(s-10); d=(d+math.pi)%(2*math.pi)-math.pi; curv.append(abs(d)/20)
vmax=[min(75, math.sqrt(1.1*9.81/max(c,1e-4))) for c in curv]   # lean-limited
# braking/accel limits
v=vmax[:]
for _ in range(3):
    for j in range(N): v[j]=min(v[j], math.sqrt(v[j-1]**2+2*5*5))      # accel 5 m/s2
    for j in reversed(range(N)): v[j]=min(v[j], math.sqrt(v[(j+1)%N]**2+2*9*5))  # brake 9 m/s2
def speed(s): return max(12, v[int((s%L)/5)%N])
out=[]; t=9*3600+30*60; s=-300.0; laps=int(sys.argv[3]); target=L*laps+200
pace=[1.0]*laps
while s<target:
    lap=int(max(s,0)//L)
    factor = 0.86 if lap==0 else (0.55 if lap==4 and (s%L)>L*0.9 else 1.0)  # out lap, slow end of lap 5 (pit-like)
    factor *= 1 - 0.01*min(lap,6)/6 + random.uniform(-0.004,0.004)
    sp=speed(s)*factor if s>=0 else 15
    p=at(s) if s>=0 else (at(0)[0]-0.0, at(0)[1]) 
    if s<0:
        h=heading(0); p=(at(0)[0]+math.cos(h)*s+math.sin(h)*25, at(0)[1]+math.sin(h)*s-math.cos(h)*25)
    x=p[0]+random.gauss(0,0.8); y=p[1]+random.gauss(0,0.8)
    lon=pts[0][0]+x/(R*k)*180/math.pi; lat=pts[0][1]+y/R*180/math.pi
    out.append((t,lat,lon,sp*3.6))
    s+=sp*0.1; t+=0.1
fmt=sys.argv[2]
if fmt=="gpx":
    print('<?xml version="1.0" encoding="UTF-8"?>\n<gpx version="1.1" creator="synthetic"><trk><name>Synthetic track day</name><trkseg>')
    for t,lat,lon,sp in out:
        h=int(t//3600); m=int(t%3600//60); sec=t%60
        print(f'<trkpt lat="{lat:.7f}" lon="{lon:.7f}"><time>2026-06-14T{h:02d}:{m:02d}:{sec:06.3f}Z</time><extensions><speed>{sp/3.6:.2f}</speed></extensions></trkpt>')
    print('</trkseg></trk></gpx>')
elif fmt=="vbo":
    print("File created on 14/06/2026 @ 09:30:00 (synthetic)\n\n[header]\nsatellites\ntime\nlatitude\nlongitude\nvelocity kmh\n\n[column names]\nsats time lat long velocity\n\n[data]")
    for t,lat,lon,sp in out:
        h=int(t//3600); m=int(t%3600//60); sec=t%60
        print(f"011 {h:02d}{m:02d}{sec:06.3f} {lat*60:+012.5f} {-lon*60:+012.5f} {sp:07.3f}")
