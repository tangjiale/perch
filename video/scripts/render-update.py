"""从仓库根目录运行 python3 video/scripts/render-update.py，需要已安装项目依赖、agent-browser 和 FFmpeg。"""
from pathlib import Path
import subprocess
import tempfile
import shutil
import uuid

root = Path(__file__).resolve().parents[2]
assets = root / 'docs/assets'
session = 'perch-' + uuid.uuid4().hex[:10]


def browser(*args):
    subprocess.run(['agent-browser', '--session', session, '--allow-file-access', *args], check=True)


with tempfile.TemporaryDirectory() as folder:
    tmp = Path(folder)
    page = tmp / 'demo.html'
    shutil.copy(assets / 'perch-icon.png', tmp)
    html = Path(__file__).with_name('update-demo.html').read_text()
    icons = {}
    for key in 'smartphone bot blocks monitor wifi battery-full calendar-days messages-square message-square list-checks terminal workflow globe square-terminal download network shield-check coins text circle-check folder'.split():
        source = (root / f'node_modules/lucide-react/dist/esm/icons/{key}.js').read_text()
        icons[key] = source.split('createLucideIcon("')[1].split(',', 1)[1].split(');')[0]
    page.write_text(html.replace('ICONS', '{'+','.join(f'"{k}":{v}' for k,v in icons.items())+'}'))
    try:
        browser('set', 'viewport', '1600', '900')
        for i in range(6):
            # 每个状态独立加载，避免片段导航复用旧画面
            browser('open', f'{page.as_uri()}?frame={i}#{i//2}-{i%2}')
            browser('screenshot', str(tmp / f'{i}.png'))
            if i in (0, 2, 5):
                name = ['mobile', 'agent', 'toolbox'][i//2]
                shutil.copy(tmp / f'{i}.png', assets / f'screenshot-{name}.png')
    finally:
        browser('close')
    # 每幅画面停留约三秒，交叠 0.4 秒
    filters = [f'[{i}:v]format=yuv444p[v{i}]' for i in range(6)]
    prev = 'v0'
    for i in range(1, 6):
        filters.append(f'[{prev}][v{i}]xfade=duration=0.4:offset={3*i}[m{i}]')
        prev = f'm{i}'
    inputs = [a for i in range(6) for a in ['-loop','1','-t','3.4','-i',str(tmp / f'{i}.png')]]
    subprocess.run(['ffmpeg','-loglevel','error','-y',*inputs,'-filter_complex',';'.join(filters),
                    '-map',f'[{prev}]','-an','-c:v','libx264','-preset','veryfast','-crf','16',
                    '-pix_fmt','yuv420p','-movflags','+faststart',str(assets / 'perch-update.mp4')],check=True)
