"""Rasterize the code-native candle/play icon at Windows resource sizes."""
from pathlib import Path
from PIL import Image,ImageDraw
root=Path(__file__).resolve().parents[1]/'rust/assets'
scale=4
im=Image.new('RGBA',(256*scale,256*scale),(0,0,0,0));d=ImageDraw.Draw(im)
box=lambda b:tuple(round(v*scale) for v in b)
d.rounded_rectangle(box((5,5,251,251)),radius=54*scale,fill='#0b1018',outline='#253241',width=6*scale)
d.line(box((39,201,211,201)),fill='#344357',width=6*scale)
for x,a,b,top,bottom in [(56,126,188,141,174),(108,87,168,105,149),(160,40,119,61,103)]:
    d.line(box((x,a,x,b)),fill='#a9e86c',width=6*scale)
    d.rounded_rectangle(box((x-12,top,x+12,bottom)),radius=4*scale,fill='#a9e86c')
d.ellipse(box((142,124,234,216)),fill='#0b1018')
d.ellipse(box((150,132,226,208)),fill='#91b9e0')
d.polygon([tuple(int(v*scale)for v in p)for p in [(178,150),(206,170),(178,190)]],fill='#0b1018')
im=im.resize((256,256),Image.Resampling.LANCZOS)
im.save(root/'app.png');im.save(root/'app.ico',sizes=[(16,16),(24,24),(32,32),(48,48),(64,64),(128,128),(256,256)])
