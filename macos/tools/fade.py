# fade.py <case dir>: when the pill and the circle start to fade and are gone, from raw pixels (frames.csv)
import csv,sys,os
d=sys.argv[1]
ev=[l.split() for l in open(d+"/events.txt")]
rows=[(float(r["display_ms"]),int(r["pill"]),int(r["circle_left"])) for r in csv.DictReader(open(d+"/frames.csv")) if r["status"]=="0"]
end=[float(t) for t,n in ev if n in("stop","cancel")][-1]
bg=204
pre=[r for r in rows if r[0]<=end][-1]
def op(v,full): return (bg-v)/max(bg-full,1)
fp,fc=pre[1],pre[2]
S=[(t,op(p,fp),op(c,fc)) for t,p,c in rows if t>=end]
def start(k): return next((r[0] for r in S if r[k]<.95),None)
def gone(k): return next((r[0] for r in S if r[k]<.05),None)
z=start(1)
f=lambda t: "never" if t is None else f"{t-z:+.0f} ms"
print(f"{os.path.basename(d)}: frames={len(rows)} full pill={fp} circle={fc} | trigger {end-z:+.0f} | pill starts +0, gone {f(gone(1))} | circle starts {f(start(2))}, gone {f(gone(2))} | last frame {S[-1][0]-z:+.0f} pill={S[-1][1]:.2f} circle={S[-1][2]:.2f}")
open(d+"/zero.txt","w").write(str(z))
if len(sys.argv)>2:
  for t,p,c in S:
    if -60<t-z<1500: print(f"{t-z:7.0f} pill={p:.2f} circle={c:.2f}")
