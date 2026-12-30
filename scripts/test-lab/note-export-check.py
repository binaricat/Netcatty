"""Read every real ZIP entry, including its CRC, empty contents, and archive order."""
import json
from pathlib import Path
import sys
from zipfile import ZipFile, ZIP_STORED

def check_archive(file, group=False):
    with (Path(__file__).with_name("note-export-seed.json")).open() as data:
        seed = json.load(data)
    names = ["Ops/Prod/A-udit.md", "Ops/Prod/a-UDIT-2.md", "空.md"]
    if group:
        names.pop()
    with ZipFile(file) as archive:
        assert archive.namelist() == names, (file, archive.namelist())
        assert archive.testzip() is None
        for index, name in enumerate(names):
            assert archive.getinfo(name).compress_type == ZIP_STORED
            assert archive.read(name) == seed[index]["content"].encode()
    print(file.name, names, flush=True)

if __name__ == "__main__":
    folder = Path(sys.argv[1])
    check_archive(folder/"all.zip")
    check_archive(folder/"group.zip", group=True)
    check_archive(folder/"nested.zip", group=True)
