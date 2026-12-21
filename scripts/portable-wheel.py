"""Use stable source identifiers in the wheel SBOM and rebuild its RECORD."""

from pathlib import Path
import base64
import csv
import hashlib
import io
import sys
import zipfile


def sanitize(wheel: Path):
    root = Path(__file__).resolve().parents[1].as_uri().encode()
    with zipfile.ZipFile(wheel) as src:
        entries = {i: src.read(i) for i in src.infolist()}
    record = next(i for i in entries if i.filename.endswith(".dist-info/RECORD"))
    rows = io.StringIO()
    writer = csv.writer(rows, lineterminator="\n")
    for info, body in entries.items():
        if info is record:
            continue
        if "/sboms/" in info.filename:
            body = body.replace(root, b"file:///source")
            entries[info] = body
        if root in body or "__pycache__" in info.filename:
            raise ValueError("unexpected local build data")
        digest = (
            base64.urlsafe_b64encode(hashlib.sha256(body).digest())
            .rstrip(b"=")
            .decode()
        )
        writer.writerow((info.filename, "sha256=" + digest, len(body)))
    writer.writerow((record.filename, "", ""))
    entries[record] = rows.getvalue().encode()
    tmp = wheel.with_suffix(".whl.tmp")
    with zipfile.ZipFile(tmp, "w") as dst:
        for info, body in entries.items():
            dst.writestr(info, body)
    tmp.replace(wheel)


if __name__ == "__main__":
    for path in sys.argv[1:]:
        sanitize(Path(path))
