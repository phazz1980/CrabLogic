#!/usr/bin/env python3
"""Sync public CrabLogic Pages only from a verified published stable Windows release."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess
import tempfile
import zipfile

REPO = 'phazz1980/CrabLogic'
ROOT = Path(__file__).resolve().parents[1]
CHIPS = ('esp32', 'esp32c3', 'esp32s3', 'esp32c6')
VERSION = r'\d+\.\d+\.\d+'
SUMMARIES = {
    'ru': 'Актуальный список изменений, исправлений и замечаний к совместимости приведён в полном описании релиза.',
    'en': 'See the full release notes for changes, fixes and compatibility information.',
    'es': 'Consulta las notas completas de la versión para conocer los cambios, correcciones y compatibilidad.',
    'zh': '完整的更新、修复和兼容性说明请参阅发布说明。',
    'hi': 'बदलावों, सुधारों और संगतता की जानकारी के लिए पूरी रिलीज़ नोट्स देखें।',
    'bn': 'পরিবর্তন, সংশোধন ও সামঞ্জস্যের তথ্যের জন্য সম্পূর্ণ রিলিজ নোট দেখুন।',
}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def gh(*args):
    return subprocess.check_output(['gh', *args], text=True, encoding='utf-8')


def digest(path):
    with path.open('rb') as f:
        return hashlib.file_digest(f, 'sha256').hexdigest()


def validate_release(release):
    tag = release.get('tag_name', '')
    require(not release.get('draft') and not release.get('prerelease'), 'Not a stable published release')
    require(re.fullmatch('v' + VERSION, tag), 'Unexpected stable tag')
    version = tag[1:]
    names = (f'CrabLogic-tauri-{version}.zip', f'CrabLogic-tauri-{version}.zip.sha256')
    selected = []
    for name in names:
        matches = [a for a in release.get('assets', []) if a.get('name') == name]
        require(len(matches) == 1, f'Missing or duplicate asset: {name}')
        a = matches[0]
        expected = f'https://github.com/{REPO}/releases/download/{tag}/{name}'
        require(a.get('state') == 'uploaded' and a.get('size', 0) > 0 and a.get('browser_download_url') == expected, f'Invalid asset: {name}')
        require(re.fullmatch(r'sha256:[a-f0-9]{64}', a.get('digest') or ''), f'No verifiable GitHub SHA-256: {name}')
        selected.append(a)
    return version, selected


def verify_package(version, assets, archive, checksum):
    for path, asset in zip((archive, checksum), assets):
        require(path.stat().st_size == asset['size'], f'Size mismatch: {path.name}')
        require('sha256:' + digest(path) == asset['digest'], f'GitHub digest mismatch: {path.name}')
    require(checksum.stat().st_size <= 1024, 'Checksum file too large')
    m = re.fullmatch(r'([a-fA-F0-9]{64})[ \t]+\*?([^\r\n]+)\r?\n?', checksum.read_text(encoding='ascii'))
    require(m and m[2] == archive.name and m[1].lower() == digest(archive), 'Published checksum does not match archive')
    with zipfile.ZipFile(archive) as z:
        require(z.namelist().count('crablogic-tauri.exe') == 1, 'Desktop executable missing')
        masters = []
        for chip in CHIPS:
            name = f'firmware/{chip}/info.toml'
            require(z.namelist().count(name) == 1 and z.getinfo(name).file_size <= 4096, f'Invalid metadata: {chip}')
            info = z.read(name).decode('utf-8')
            matches = re.findall(r'^version\s*=\s*"(' + VERSION + r')"\s*$', info, re.M)
            require(len(matches) == 1, f'Invalid master version: {chip}')
            require(z.namelist().count(f'firmware/{chip}/crab-master-rs.elf') == 1, f'Missing master: {chip}')
            masters.append(matches[0])
    require(len(set(masters)) == 1, 'Master versions differ: manual site update required')
    return {'version': version, 'master_version': masters[0], 'zip_url': assets[0]['browser_download_url'],
            'checksum_url': assets[1]['browser_download_url'], 'sha256': m[1].lower(),
            'checksum_sha256': assets[1]['digest'].split(':')[1],
            'release_url': f'https://github.com/{REPO}/releases/tag/v{version}'}


def render(html, info, previous=None):
    old = re.search(r'data-i="beta">(' + VERSION + r')</span>', html)
    require(old, 'Cannot find current site version')
    old = old[1]
    old_master = re.search(r'Комплект содержит мастер (' + VERSION + r')', html)
    require(old_master, 'Cannot find current site master version')
    old_master = old_master[1]
    if previous:
        require(previous['version'] == old and previous['master_version'] == old_master, 'Site manifest and page disagree')
    require(tuple(map(int, info['version'].split('.'))) >= tuple(map(int, old.split('.'))), 'Latest release is older than site: manual rollback required')
    if old != info['version']:
        require(old != old_master, 'Ambiguous old version')
        html = html.replace(old, info['version'])
        html = re.sub(r'(<p data-i="np">).*?(</p>)', lambda m:m[1]+SUMMARIES['ru']+m[2], html, count=1, flags=re.S)
        for lang in ('en','es','zh','hi','bn'):
            pattern = rf'(^"{lang}":\{{[^\n]*?"np":)"(?:[^"\\]|\\.)*"'
            html, count = re.subn(pattern, lambda m:m[1]+json.dumps(SUMMARIES[lang], ensure_ascii=False), html, count=1, flags=re.M)
            require(count == 1, f'Cannot update summary: {lang}')
    if old_master != info['master_version']:
        html = html.replace(old_master, info['master_version'])
    for field in ('zip_url','checksum_url','release_url'):
        require(info[field] in html, f'Site link missing: {field}')
    require(html.count('data-i="beta">'+info['version']) == 1, 'Version not updated')
    require(len(re.findall(r'"beta":"'+re.escape(info['version'])+r'"', html)) == 5, 'Translations not updated')
    return html


def sync(docs):
    release = json.loads(gh('api', f'repos/{REPO}/releases/latest'))
    version, assets = validate_release(release)
    manifest_path = docs/'release.json'
    old = json.loads(manifest_path.read_text(encoding='utf-8')) if manifest_path.exists() else None
    page = docs/'index.html'
    html = page.read_text(encoding='utf-8')
    if old and old['version'] == version and 'sha256:'+old['sha256'] == assets[0]['digest'] and 'sha256:'+old.get('checksum_sha256','') == assets[1]['digest']:
        require(render(html, old, old) == html, 'Site changed unexpectedly')
        print(f'Site already current: {version}')
        return
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        gh('release','download','v'+version,'--repo',REPO,'--dir',temp,'--pattern',assets[0]['name'],'--pattern',assets[1]['name'])
        info = verify_package(version, assets, root/assets[0]['name'], root/assets[1]['name'])
    updated = render(html, info, old)
    # All checks finish before either output is changed.
    page.write_text(updated,encoding='utf-8',newline='\n')
    manifest_path.write_text(json.dumps(info,ensure_ascii=False,indent=2)+'\n',encoding='utf-8',newline='\n')
    print(f'Verified stable release {version}, master {info["master_version"]}, SHA-256 {info["sha256"]}')


if __name__ == '__main__':
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--docs',type=Path,default=ROOT/'docs')
    a=p.parse_args()
    sync(a.docs)
