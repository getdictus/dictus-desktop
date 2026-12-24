# sheet.py <case dir> <label> <out.png>: captured frames of the closing, times relative to the start of the pill's fade
import csv,glob,os,subprocess,sys
d,label,out=sys.argv[1:4]
z=float(open(d+"/zero.txt").read())
fs=sorted((float(os.path.basename(f)[2:-4]),f) for f in glob.glob(d+"/f_*.png"))
hide=[float(r["display_ms"]) for r in csv.DictReader(open(d+"/frames.csv")) if r["status"]=="3" and float(r["display_ms"])>z]
cmd=["magick","-background","white","-font","/System/Library/Fonts/Helvetica.ttc","-pointsize","24","-gravity","west","label:"+label]
last=None
for t in (-100,0,50,100,150,200,250,300,600,1000):
  at=[x for x in fs if x[0]<=z+t+1]
  if not at: continue
  gone=hide and z+t>=hide[0]
  cmd+=["(","-size","220x168","-gravity","center","label:%+d ms"%t,at[-1][1],"+append",")"]
if hide: cmd+=["+size","label:window hidden at %+.0f ms"%(hide[0]-z)]
subprocess.run(cmd+["-append","-resize","60%",out],check=True); print(out, "hidden %+.0f"%(hide[0]-z) if hide else "hide not seen")
