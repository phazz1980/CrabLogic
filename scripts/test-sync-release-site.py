import importlib.util
import pathlib
import tempfile
import unittest
import zipfile

ROOT=pathlib.Path(__file__).resolve().parents[1]
spec=importlib.util.spec_from_file_location('updater',ROOT/'scripts/sync-release-site.py')
u=importlib.util.module_from_spec(spec);spec.loader.exec_module(u)

class ReleaseSiteTest(unittest.TestCase):
    def package(self, root, version='2.10.4', incompatible=False):
        tag='v'+version
        archive=root/f'CrabLogic-tauri-{version}.zip'
        checksum=root/(archive.name+'.sha256')
        with zipfile.ZipFile(archive,'w') as z:
            z.writestr('crablogic-tauri.exe', b'executable fixture')
            for i,chip in enumerate(u.CHIPS):
                kernel='2.5.13' if incompatible and i==0 else '2.5.12'
                z.writestr(f'firmware/{chip}/info.toml',f'version = "{kernel}"\n')
                z.writestr(f'firmware/{chip}/crab-master-rs.elf',b'fixture')
        checksum.write_text(u.digest(archive)+'  '+archive.name+'\n',encoding='ascii')
        assets=[{'name':p.name,'size':p.stat().st_size,'state':'uploaded','digest':'sha256:'+u.digest(p),'browser_download_url':f'https://github.com/{u.REPO}/releases/download/{tag}/{p.name}'} for p in (archive,checksum)]
        return {'tag_name':tag,'draft':False,'prerelease':False,'assets':assets}, archive, checksum

    def test_valid_package_and_page(self):
        with tempfile.TemporaryDirectory() as t:
            release,a,c=self.package(pathlib.Path(t));version,assets=u.validate_release(release)
            info=u.verify_package(version,assets,a,c)
            self.assertEqual(info['master_version'],'2.5.12')
            self.assertEqual(info['sha256'],u.digest(a))
            html=(ROOT/'docs/index.html').read_text(encoding='utf-8')
            old=u.re.search(r'data-i="beta">('+u.VERSION+r')</span>',html)[1]
            # Always exercise a real future version, independently of the current production page.
            newer=f'{int(old.split(".")[0])+1}.0.0'
            release,a,c=self.package(pathlib.Path(t),newer);version,assets=u.validate_release(release);info=u.verify_package(version,assets,a,c)
            result=u.render(html,info)
            self.assertEqual(result.count('"beta":"'+newer+'"'),5)
            self.assertIn('data-i="beta">'+newer,result)
            self.assertNotIn('/download/v'+old+'/',result)
            self.assertNotIn('/tag/v'+old,result)
            self.assertIn(info['checksum_url'],result)
            for text in u.SUMMARIES.values(): self.assertIn(text,result)
            self.assertEqual(u.render(result,info,info),result)

    def test_prerelease_draft_and_bad_tag_rejected(self):
        with tempfile.TemporaryDirectory() as t:
            release,_,_=self.package(pathlib.Path(t))
            for field in ('prerelease','draft'):
                with self.assertRaises(ValueError):u.validate_release({**release,field:True})
            with self.assertRaises(ValueError):u.validate_release({**release,'tag_name':'v2.10.4-rc1'})

    def test_missing_duplicate_and_forged_assets(self):
        with tempfile.TemporaryDirectory() as t:
            release,_,_=self.package(pathlib.Path(t))
            for assets in (release['assets'][:1],release['assets']+[release['assets'][0]], [{'name':release['assets'][0]['name'],'size':5,'state':'uploaded','browser_download_url':'https://example.com/evil.zip','digest':'sha256:'+'1'*64},release['assets'][1]]):
                with self.assertRaises(ValueError):u.validate_release({**release,'assets':assets})

    def test_bad_checksum_or_digest(self):
        with tempfile.TemporaryDirectory() as t:
            release,a,c=self.package(pathlib.Path(t));version,assets=u.validate_release(release)
            with self.assertRaises(ValueError):u.verify_package(version,[{**assets[0],'digest':'sha256:'+'0'*64},assets[1]],a,c)
            c.write_text('0'*64+'  '+a.name+'\n',encoding='ascii')
            with self.assertRaises(ValueError):u.verify_package(version,[assets[0],{**assets[1],'digest':'sha256:'+u.digest(c),'size':c.stat().st_size}],a,c)

    def test_inconsistent_master_versions(self):
        with tempfile.TemporaryDirectory() as t:
            release,a,c=self.package(pathlib.Path(t),incompatible=True);version,assets=u.validate_release(release)
            with self.assertRaises(ValueError):u.verify_package(version,assets,a,c)

if __name__=='__main__':unittest.main()
