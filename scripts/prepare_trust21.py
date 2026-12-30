"""Build a private, synthetic PDF trust fixture set. No store or profile writes."""
import argparse
import ctypes as ct
import hashlib
import io
import subprocess
import tempfile
from datetime import datetime, timedelta, timezone
from pathlib import Path

from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization as ser
from cryptography.hazmat.primitives.asymmetric import rsa
from cryptography.hazmat.primitives.serialization import pkcs7
from cryptography.x509.oid import NameOID, ExtendedKeyUsageOID as Usage, ObjectIdentifier
from pypdf import PdfReader, PdfWriter
from pypdf.generic import ArrayObject, ByteStringObject, DictionaryObject, NameObject, NumberObject, TextStringObject
from reportlab.pdfgen.canvas import Canvas

ROOT = Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--openssl", type=Path, default=Path("C:/Program Files/Git/usr/bin/openssl.exe"))
parser.add_argument("--set", default="trust-extra", help="New directory name under dist")
args = parser.parse_args()
if not args.set.replace("-", "").isalnum():
    parser.error("Supply a directory name only")
out = ROOT / "dist" / args.set
out.mkdir(parents=True)
now = datetime.now(timezone.utc).replace(microsecond=0)
delta = timedelta(days=1)
PEM = ser.Encoding.PEM
DER = ser.Encoding.DER
usage_doc = ObjectIdentifier("1.3.6.1.5.5.7.3.36")
hash_alg = hashes.SHA256()


def issue(name, parent=None, usage=None, expired=False):
    key = rsa.generate_private_key(public_exponent=65537, key_size=2048)
    subject = x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, "RDF Demo " + name)])
    issuer = subject if not parent else parent[1].subject
    signing_key = key if not parent else parent[0]
    ca = usage is None
    builder = (x509.CertificateBuilder().subject_name(subject).issuer_name(issuer)
               .serial_number(x509.random_serial_number()).public_key(key.public_key())
               .not_valid_before(now - (120 if ca else 60)*delta)
               .not_valid_after(now + (-2 if expired else 300 if not ca else 900)*delta)
               .add_extension(x509.BasicConstraints(ca=ca, path_length=None), True)
               .add_extension(x509.KeyUsage(True, False, False, False, False, ca, ca, False, False), True)
               .add_extension(x509.SubjectKeyIdentifier.from_public_key(key.public_key()), False)
               .add_extension(x509.AuthorityKeyIdentifier.from_issuer_public_key(signing_key.public_key()), False))
    if usage:
        builder = builder.add_extension(x509.ExtendedKeyUsage([usage]), usage == Usage.TIME_STAMPING)
    return key, builder.sign(signing_key, hash_alg)


def crl(issuer, number, revoked=None, stale=False, alternate=None):
    builder = (x509.CertificateRevocationListBuilder().issuer_name(issuer[1].subject)
               .last_update(now - (10 if stale else 1)*delta).next_update(now + (-2 if stale else 30)*delta)
               .add_extension(x509.CRLNumber(number), False)
               .add_extension(x509.AuthorityKeyIdentifier.from_issuer_public_key(issuer[0].public_key()), False))
    if revoked:
        builder = builder.add_revoked_certificate(x509.RevokedCertificateBuilder()
            .serial_number(revoked[1].serial_number).revocation_date(now - 15*delta).build())
    return builder.sign((alternate or issuer)[0], hash_alg).public_bytes(DER)


# Let Windows encode unsigned CMS attributes and attach CRLs. All returned
# values are DER encodings or opaque handles owned by the current process.
class Blob(ct.Structure):
    _fields_ = [("size", ct.c_uint32), ("data", ct.c_char_p)]


class Attribute(ct.Structure):
    _fields_ = [("oid", ct.c_char_p), ("count", ct.c_uint32), ("values", ct.POINTER(Blob))]


class AddAttribute(ct.Structure):
    _fields_ = [("size", ct.c_uint32), ("signer", ct.c_uint32), ("blob", Blob)]


class Message:
    crypt = ct.WinDLL("crypt32", use_last_error=True)
    crypt.CryptMsgOpenToDecode.restype = ct.c_void_p

    def __init__(self, cms):
        self.handle = ct.c_void_p(self.crypt.CryptMsgOpenToDecode(0x10001, 0, 0, None, None, None))
        if not self.handle:
            raise ct.WinError(ct.get_last_error())
        self.check(self.crypt.CryptMsgUpdate(self.handle, cms, len(cms), True))

    def check(self, ok):
        if not ok:
            raise ct.WinError(ct.get_last_error())

    def get(self, param):
        size = ct.c_uint32()
        self.check(self.crypt.CryptMsgGetParam(self.handle, param, 0, None, ct.byref(size)))
        value = ct.create_string_buffer(size.value)
        self.check(self.crypt.CryptMsgGetParam(self.handle, param, 0, value, ct.byref(size)))
        return value.raw[:size.value]

    def add_timestamp(self, token):
        attr = Attribute(b"1.2.840.113549.1.9.16.2.14", 1, ct.pointer(Blob(len(token), token)))
        size = ct.c_uint32()
        self.check(self.crypt.CryptEncodeObjectEx(0x10001, 22, ct.byref(attr), 0, None, None, ct.byref(size)))
        buf = ct.create_string_buffer(size.value)
        self.check(self.crypt.CryptEncodeObjectEx(0x10001, 22, ct.byref(attr), 0, None, buf, ct.byref(size)))
        add = AddAttribute(ct.sizeof(AddAttribute), 0, Blob(size.value, buf.raw))
        self.check(self.crypt.CryptMsgControl(self.handle, 0, 8, ct.byref(add)))

    def add_crl(self, content):
        value = Blob(len(content), content)
        self.check(self.crypt.CryptMsgControl(self.handle, 0, 12, ct.byref(value)))

    def finish(self):
        result = self.get(29)
        self.check(self.crypt.CryptMsgClose(self.handle))
        return result


def openssl(*commands):
    result = subprocess.run([str(args.openssl), *commands], cwd=work, capture_output=True, check=False)
    if result.returncode:
        raise RuntimeError(result.stderr.decode(errors="replace"))


def timestamp(content):
    (work/"input.bin").write_bytes(content)
    openssl("ts", "-query", "-data", "input.bin", "-sha256", "-cert", "-out", "query.tsq")
    openssl("ts", "-reply", "-config", "tsa.cnf", "-queryfile", "query.tsq", "-token_out", "-out", "token.der")
    openssl("ts", "-verify", "-queryfile", "query.tsq", "-in", "token.der", "-token_in", "-CAfile", "root.pem")
    return (work/"token.der").read_bytes()


def detached(content, signer, stamp, evidence, missing=False):
    builder = pkcs7.PKCS7SignatureBuilder().set_data(content).add_signer(signer[1], signer[0], hash_alg)
    if not missing:
        builder = builder.add_certificate(issuer[1]).add_certificate(root[1])
    blob = builder.sign(DER, [pkcs7.PKCS7Options.Binary, pkcs7.PKCS7Options.DetachedSignature])
    message = Message(blob)
    if stamp:
        data = message.get(27) if stamp == "valid" else b"unrelated synthetic signature"
        token = timestamp(data)
        message.add_timestamp(token)
    for entry in evidence:
        message.add_crl(entry)
    cms = message.finish()
    (work/"signed.der").write_bytes(cms)
    (work/"covered.bin").write_bytes(content)
    openssl("cms", "-verify", "-binary", "-inform", "DER", "-in", "signed.der",
            "-content", "covered.bin", "-noverify", "-out", "detached.bin")
    assert (work/"detached.bin").read_bytes() == content
    return cms


def create_page():
    data = io.BytesIO()
    page = Canvas(data, pagesize=(540, 690), pageCompression=0)
    page.setFillColorRGB(0.05, 0.18, 0.27)
    page.rect(0, 440, 540, 250, fill=1, stroke=0)
    page.setFillColorRGB(0.49, 0.91, 0.81)
    page.setFont("Helvetica-Bold", 11)
    page.drawString(45, 636, "HARBOUR    /    RESEARCH OFFICE")
    page.setFillColorRGB(1, 1, 1)
    page.setFont("Helvetica-Bold", 31)
    page.drawString(45, 540, "Fieldwork approval")
    page.setFont("Helvetica", 14)
    page.drawString(45, 502, "Review copy    /    synthetic data only")
    page.setFillColorRGB(0.08, 0.22, 0.32)
    for i, (title, value) in enumerate([("Study", "Estuary sampling"), ("Visit", "Harbour Bay"), ("Duration", "2 days")]):
        page.setFont("Helvetica", 13)
        page.drawString(46, 375 - i*60, title)
        page.setFont("Helvetica-Bold", 14)
        page.drawString(214, 375 - i*60, value)
        page.setStrokeColorRGB(0.78, 0.86, 0.89)
        page.line(46, 355 - i*60, 490, 355 - i*60)
    page.setFont("Helvetica", 12)
    page.drawString(46, 115, "Verify the digital signature before relying on this copy.")
    page.setFont("Helvetica-Bold", 10)
    page.drawString(46, 55, "RDF DEMO    /    LOCAL TEST CERTIFICATES ONLY")
    page.save()
    return data.getvalue()


def signed_pdf(name, signer=None, stamp=None, evidence=(), base=None, kind="adbe.pkcs7.detached"):
    incremental = base is not None
    payload = create_page() if not incremental else base
    writer = PdfWriter(io.BytesIO(payload), incremental=True) if incremental else PdfWriter(clone_from=io.BytesIO(payload))
    pdf = writer.root_object
    doc_stamp = kind == "ETSI.RFC3161"
    signature = DictionaryObject({
        NameObject("/Type"): NameObject("/DocTimeStamp" if doc_stamp else "/Sig"),
        NameObject("/Filter"): NameObject("/Adobe.PPKLite"),
        NameObject("/SubFilter"): NameObject("/" + kind),
        NameObject("/ByteRange"): ArrayObject([NumberObject(x) for x in (0, 1111111111, 2222222222, 3333333333)]),
        NameObject("/Contents"): ByteStringObject(b"7"*16384),
        NameObject("/M"): TextStringObject("D:20010101000000Z"),
    })
    field = writer._add_object(DictionaryObject({
        NameObject("/Type"):NameObject("/Annot"), NameObject("/Subtype"):NameObject("/Widget"),
        NameObject("/FT"):NameObject("/Sig"), NameObject("/F"):NumberObject(132),
        NameObject("/T"):TextStringObject(name), NameObject("/V"):writer._add_object(signature),
        NameObject("/P"):writer.pages[0].indirect_reference,
        NameObject("/Rect"):ArrayObject([NumberObject(0) for _ in range(4)])
    }))
    if "/AcroForm" not in pdf:
        pdf[NameObject("/AcroForm")] = writer._add_object(DictionaryObject({
            NameObject("/SigFlags"):NumberObject(3),NameObject("/Fields"):ArrayObject()
        }))
    pdf["/AcroForm"]["/Fields"].append(field)
    if "/Annots" not in writer.pages[0]:
        writer.pages[0][NameObject("/Annots")] = ArrayObject()
    writer.pages[0]["/Annots"].append(field)
    if doc_stamp:
        pdf[NameObject("/Version")] = NameObject("/2.0")
    result = io.BytesIO()
    writer.write(result)
    data = result.getvalue()
    if incremental:
        assert data.startswith(base)
    start = data.index(b"<" + b"37"*24)
    end = data.index(b">",start)+1
    marker = b"1111111111 2222222222 3333333333"
    actual = b"%010d %010d %010d" % (start, end, len(data)-end)
    assert data.count(marker)==1 and len(actual)==len(marker)
    data = data.replace(marker, actual)
    covered = data[:start]+data[end:]
    if doc_stamp:
        cms = timestamp(covered)
        if evidence:
            message = Message(cms)
            for entry in evidence:
                message.add_crl(entry)
            cms = message.finish()
            (work/"combined.tst").write_bytes(cms)
            openssl("ts", "-verify", "-data", "input.bin", "-in", "combined.tst", "-token_in", "-CAfile", "root.pem")
    else:
        cms = detached(covered, signer, stamp, evidence, missing=name=="MissingIssuer")
    assert len(cms) <= 16384
    data = data[:start+1] + cms.hex().encode().ljust(2*16384,b"0") + data[end-1:]
    assert PdfReader(io.BytesIO(data)).pages[0]
    (out/(name+".pdf")).write_bytes(data)
    print(name, "signed bytes", len(data), "CMS",len(cms))
    return data


root = issue("Root")
issuer = issue("Intermediate", root)
author = issue("S. Chen", issuer, usage_doc)
revoked = issue("Revoked", issuer, usage_doc)
tsa = issue("Timestamp Authority", issuer, Usage.TIME_STAMPING)
expired = issue("Expired", issuer, usage_doc, expired=True)
wrong = issue("Web only", issuer, Usage.SERVER_AUTH)
good = [crl(root, 1), crl(issuer, 2, revoked=revoked)]
(out/"Root.cer").write_bytes(root[1].public_bytes(DER))
with tempfile.TemporaryDirectory(dir=out) as tmp:
    work = Path(tmp)
    (work/"root.pem").write_bytes(root[1].public_bytes(PEM))
    (work/"ca.pem").write_bytes(issuer[1].public_bytes(PEM)+root[1].public_bytes(PEM))
    (work/"tsa.pem").write_bytes(tsa[1].public_bytes(PEM))
    (work/"tsa.key").write_bytes(tsa[0].private_bytes(PEM, ser.PrivateFormat.PKCS8, ser.NoEncryption()))
    (work/"serial").write_text("01\n",encoding="ascii")
    (work/"tsa.cnf").write_text("""[tsa]
default_tsa = unit
[unit]
serial = serial
signer_cert = tsa.pem
signer_key = tsa.key
certs = ca.pem
signer_digest = sha256
default_policy = 1.3.6.1.4.1.55555.1
digests = sha256
accuracy = secs:1
ordering = no
tsa_name = yes
ess_cert_id_chain = no
ess_cert_id_alg = sha256
""", encoding="ascii")
    offline = signed_pdf("Offline", author)
    signed = signed_pdf("Timestamped", author, "valid", good)
    signed_pdf("Stale", author, evidence=[good[0],crl(issuer, 3, stale=True)])
    signed_pdf("Revoked", revoked, evidence=good)
    signed_pdf("Expired", expired, evidence=good)
    signed_pdf("WrongUsage", wrong, evidence=good)
    signed_pdf("ForeignStamp", author, "foreign", good)
    signed_pdf("DocumentStamp",kind="ETSI.RFC3161")
    signed_pdf("Revisions",author,base=offline,evidence=good)
    signed_pdf("ArchiveStamp",base=offline,kind="ETSI.RFC3161",evidence=good)
    signed_pdf("RevokedStamp",author,"valid",[good[0],crl(issuer,9,revoked=tsa)])
    signed_pdf("MissingIssuer",author)
    signed_pdf("Unsupported",author,kind="RDF.unknown")
    signed_pdf("WrongCrl",author,evidence=[good[0],crl(issuer, 4, alternate=root)])
    assert signed.count(b"Estuary sampling")==1
    (out/"Changed.pdf").write_bytes(signed.replace(b"Estuary sampling",b"Estuary Sampling"))
    (out/"Appended.pdf").write_bytes(signed+b"\n% Later note\n")
    print("Original signed document",hashlib.sha256(signed).hexdigest())
print("PASS", out)
