"""用版本内序号归档本地安装包，独立于 Android versionCode。"""
import argparse
import os
import plistlib
import re
import shutil
import subprocess
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZIP_DEFLATED, ZipFile

ROOT = Path(__file__).resolve().parent
OUTPUT = ROOT / "build" / "packages" / "local"
APP = "Payload/Runner.app"


def next_build(version, output=OUTPUT):
    # 按版本分目录，避免旧目录中的 GitHub 运行号及 ABI 偏移量混入统计。
    pattern = re.compile(rf"Perch_{re.escape(version)}_build([1-9][0-9]*)(?:_unsigned\.ipa|\.apk)")
    indices = [int(m[1]) for p in (output / version).glob("*")
               if (m := pattern.fullmatch(p.name))]
    return max(indices, default=0) + 1


def pack_ipa(app, target):
    # 使用可定位的 ZIP 文件，写入明确的根目录，不携带 AppleDouble 和扩展属性。
    with ZipFile(target, "x", compression=ZIP_DEFLATED, allowZip64=False) as archive:
        archive.write(app, "Payload/")
        archive.write(app, APP)
        for item in sorted(app.rglob("*")):
            relative = item.relative_to(app)
            if any(part.startswith(".") or part == "__MACOSX" for part in relative.parts):
                continue
            if item.is_symlink():
                raise ValueError(f"不支持的符号链接 {relative}")
            archive.write(item, f"{APP}/{relative.as_posix()}")


def package_info(source):
    if source.suffix == ".ipa":
        with ZipFile(source) as archive:
            if archive.testzip() or archive.read(f"{APP}/Runner")[:4] != b"\xcf\xfa\xed\xfe":
                raise ValueError("IPA 损坏或主程序格式错误")
            info = plistlib.loads(archive.read(f"{APP}/Info.plist"))
            widget = plistlib.loads(archive.read(f"{APP}/PlugIns/RecordingWidget.appex/Info.plist"))
            if any(info[k] != widget[k] for k in ("CFBundleShortVersionString", "CFBundleVersion")):
                raise ValueError("主程序与录音扩展版本不一致")
            return info["CFBundleShortVersionString"], info["CFBundleVersion"], "_unsigned.ipa"
    if source.suffix == ".apk":
        aapt = os.environ.get("AAPT", "aapt")
        data = subprocess.check_output([aapt, "dump", "badging", source], text=True)
        info = dict(re.findall(r"(\w+)='([^']*)'", data.splitlines()[0]))
        resources = subprocess.check_output([aapt, "dump", "--values", "resources", source], text=True)
        match = re.search(r':string/perch_build_index:.*\n\s*\(string\d*\) "([0-9]+)"', resources)
        if not match:
            raise ValueError("APK 未包含版本内构建号，请重新构建")
        return info["versionName"], match[1], ".apk"
    raise ValueError("仅支持 Runner.app、未签名 IPA 和 APK")


def archive_package(source, output=OUTPUT, destination=None):
    with TemporaryDirectory() as temp:
        if source.name == "Runner.app":
            app, source = source, Path(temp) / "unsigned.ipa"
            pack_ipa(app, source)
        version, build, suffix = package_info(source)
        if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version) or not re.fullmatch(r"[1-9][0-9]*", build):
            raise ValueError("版本或构建号格式不正确")
        target = destination or output / version / f"Perch_{version}_build{build}{suffix}"
        target.parent.mkdir(parents=True, exist_ok=True)
        with source.open("rb") as src, target.open("xb") as dest:
            shutil.copyfileobj(src, dest)
        return target


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--next", action="store_true", help="查看当前版本下一个序号")
    parser.add_argument("--destination", type=Path, help="指定单个产物的 CI 目标路径")
    parser.add_argument("files", nargs="*", type=Path)
    args = parser.parse_args()
    if args.next:
        pubspec = (ROOT / "pubspec.yaml").read_text(encoding="utf-8")
        print(next_build(re.search(r"^version:\s*(\d+\.\d+\.\d+)", pubspec, re.M)[1]))
    elif not args.files or (args.destination and len(args.files) != 1):
        parser.error("请指定安装包文件或 --next")
    for file in args.files:
        try:
            print(archive_package(file, destination=args.destination))
        except FileExistsError as error:
            parser.error(f"{error.filename} 已存在，请使用下一个版本内序号")
