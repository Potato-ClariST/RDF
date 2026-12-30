"""Check final synthetic artifacts with pypdf and OpenSSL, no private key or live request."""
import argparse
import hashlib
import subprocess
from pathlib import Path
from tempfile import TemporaryDirectory
from pypdf import PdfReader
from cryptography import x509
from cryptography.hazmat.primitives.serialization import Encoding

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--openssl",type=Path,default=Path("C:/Program Files/Git/usr/bin/openssl.exe"))
parser.add_argument("--set",default="trust-extra")
args = parser.parse_args()
if not args.set.replace("-","").isalnum():
    parser.error("Supply a directory name only")
root = Path(__file__).resolve().parents[1] / "dist" / args.set
cert = x509.load_der_x509_certificate((root/"Root.cer").read_bytes())
assert cert.subject.rfc4514_string() == "CN=RDF Demo Root"
seen = 0
with TemporaryDirectory(dir=root) as tmp:
    tmp = Path(tmp)
    (tmp/"root.pem").write_bytes(cert.public_bytes(Encoding.PEM))
    for path in sorted(root.glob("*.pdf")):
        original = path.read_bytes()
        doc = PdfReader(path)
        form = doc.trailer["/Root"]["/AcroForm"]
        fields = form["/Fields"]
        assert len(fields) == (2 if path.stem in ("Revisions","ArchiveStamp") else 1)
        for index,field in enumerate(fields, start=1):
            sig = field.get_object()["/V"]
            assert sig["/M"] == "D:20010101000000Z"
            zero,start,end,length = sig["/ByteRange"]
            last = end + length
            assert zero==0 and start<end<last<=len(original)
            content = original[:start]+original[end:last]
            assert original[:last].rstrip().endswith(b"%%EOF")
            assert (last < len(original)) == (index<len(fields) or path.stem=="Appended")
            binary=bytes.fromhex(original[start+1:end-1].decode("ascii"))
            assert binary == bytes(sig["/Contents"])
            (tmp/"cms.der").write_bytes(binary)
            (tmp/"covered.bin").write_bytes(content)
            if sig["/SubFilter"] == "/ETSI.RFC3161":
                command = ["ts","-verify","-data","covered.bin","-in","cms.der","-token_in","-CAfile","root.pem"]
            else:
                command = ["cms","-verify","-binary","-inform","DER","-in","cms.der","-content","covered.bin","-noverify","-out","verified.bin"]
            result = subprocess.run([str(args.openssl),*command],cwd=tmp,capture_output=True)
            if path.stem=="Changed":
                assert result.returncode!=0 and b"verification failure" in result.stderr.lower()
                state="changed"
            else:
                assert result.returncode==0, (path,result.stderr.decode(errors="replace"))
                state="content valid"
            seen += 1
            print(path.name,index,sig["/SubFilter"],last,len(original),state)
        assert hashlib.sha256(path.read_bytes()).digest()==hashlib.sha256(original).digest()
assert seen==18
print("PASS",seen,"signed revisions checked without modifying source")
