"""Writes a mailbox of mails in every form that Python's email library makes, each
with one made up number in a known place, and which of them have to be named."""
import json
import random
import sys
from email.message import EmailMessage
from email.mime.application import MIMEApplication
from email.mime.image import MIMEImage
from email.policy import SMTP
from pathlib import Path

DRAW = random.Random(20261228)
SCALE = int(sys.argv[2]) if len(sys.argv) > 2 and __name__ == "__main__" else 1
TEXTS = {
    "nl": "Beste Zork,\n\nHierbij de gegevens van uw aanvraag. Wij hebben uw burgerservicenummer ontvangen en de zaak in behandeling genomen, zoals afgesproken.\n\n{number}\n\nMet vriendelijke groet,\nHet team\n",
    "de": "Sehr geehrter Herr Zork,\n\nanbei die Daten Ihres Antrags. Wir haben Ihre Nummer erhalten und bearbeiten die Sache wie vereinbart; für Rückfragen stehen wir gern zur Verfügung.\n\n{number}\n\nMit freundlichen Grüßen\n",
    "fr": "Cher Zork,\n\nVoici les données de votre demande. Nous avons bien reçu votre numéro et nous traitons le dossier comme convenu, à très bientôt.\n\n{number}\n\nCordialement,\nL'équipe\n",
    "zh": "你好，\n\n这是您申请的资料。我们已经收到您的号码，并按约定处理此事，如有问题请随时联系我们。\n\n{number}\n\n此致\n",
    "ru": "Здравствуйте,\n\nВот данные вашей заявки. Мы получили ваш номер и обрабатываем дело, как договорились, спасибо.\n\n{number}\n\nС уважением\n",
    "en": "Dear Zork,\n\nHere is what we have for your request. We received your number and are handling the case as agreed, so there is nothing to do for you.\n\n{number}\n\nKind regards\n",
}
CHARSETS = {"nl": "utf-8", "de": "iso-8859-1", "fr": "utf-8", "zh": "utf-8", "ru": "windows-1251", "en": "us-ascii"}
PICTURE = bytes.fromhex("89504e470d0a1a0a0000000d49484452000000010000000108060000001f15c4890000000d4944415478da63640000000600025e1a2d1e0000000049454e44ae426082")


def bsn():
    while True:
        digits = [DRAW.randint(0, 9) for _ in range(8)]
        if digits[0] == 0:
            continue
        last = sum(d * w for d, w in zip(digits, range(9, 1, -1))) % 11
        if last == 10:
            continue
        digits.append(last)
        if sum(d * w for d, w in zip(digits, [9, 8, 7, 6, 5, 4, 3, 2, -1])) % 11 == 0:
            return "".join(map(str, digits))


def body(language, number, label="BSN"):
    text = TEXTS[language].format(number=f"{label}: {number}")
    if language == "en":
        text = text.encode("ascii", "replace").decode()
    return text


def put(message, text, language, cte):
    charset = CHARSETS[language]
    try:
        text.encode(charset)
    except UnicodeEncodeError:
        charset = "utf-8"
    message.set_content(text, charset=charset, cte=cte)


def make(form, language, number):
    """Returns the message and whether its number is only in what is named."""
    message = EmailMessage(policy=SMTP)
    message["From"] = "Sender <sender@example.org>"
    message["To"] = "Zork <zork@example.org>"
    message["Subject"] = "Gegevens " + "van uw aanvraag " * DRAW.randint(1, 8)
    named = False
    if form == "plain":
        put(message, body("en", number), "en", "7bit")
    elif form == "8bit":
        put(message, body(language, number), language, "8bit")
        if CHARSETS[language] == "us-ascii":
            message.set_content(body("en", number))
    elif form == "qp":
        put(message, body(language, number), language, "quoted-printable")
    elif form == "qp-wrapped":
        text = ("woord " * 14).strip() + " BSN: " + number + " " + ("rest " * 10) + "\n"
        message.set_content(TEXTS["nl"].format(number="x") + text, charset="utf-8", cte="quoted-printable")
    elif form == "qp-equals":
        message.set_content(f"Beste,\n\nBSN={number} en a=b=c\n", cte="quoted-printable")
    elif form == "base64":
        put(message, body(language, number), language, "base64")
        named = True
    elif form == "alternative":
        put(message, body(language, number), language, "quoted-printable")
        message.add_alternative("<html><body><p>" + body(language, number).replace("\n", "<br>") + "</p></body></html>", subtype="html", cte="quoted-printable")
    elif form == "csv-attachment":
        put(message, "Zie bijlage.\n\nMet groet\n", "nl", "quoted-printable")
        message.add_attachment(f"naam;bsn\nZork;{number}\n".encode(), maintype="text", subtype="csv", filename="klanten-" + "lang" * 20 + ".csv")
        named = True
    elif form == "pdf-attachment":
        put(message, "Zie bijlage.\n", "nl", "quoted-printable")
        message.add_attachment(b"%PDF-1.4\n(BSN " + number.encode() + b")\n%%EOF\n" + bytes(range(256)) * 4, maintype="application", subtype="pdf", filename="contract.pdf")
        named = True
    elif form == "picture-attachment":
        put(message, body(language, number), language, "quoted-printable")
        message.add_attachment(PICTURE, maintype="image", subtype="png", filename="logo.png")
    elif form == "related-picture":
        put(message, body("nl", number), "nl", "quoted-printable")
        message.add_alternative("<html><body><p>BSN: " + number + '</p><img src="cid:logo"></body></html>', subtype="html", cte="quoted-printable")
        message.get_payload()[1].add_related(PICTURE, "image", "png", cid="<logo>")
    elif form == "forwarded":
        inner = EmailMessage(policy=SMTP)
        inner["From"] = "Inner <inner@example.org>"
        inner["Subject"] = "Doorgestuurd"
        put(inner, body(language, number), language, "quoted-printable")
        put(message, "Zie hieronder.\n", "nl", "7bit")
        message.add_attachment(inner)
    elif form == "long-line":
        message.set_content(f"BSN: {number} " + "x" * DRAW.randint(1_100_000, 1_400_000) + "\n", cte="7bit")
        message.replace_header("Content-Transfer-Encoding", "7bit")
    elif form == "long-qp-line":
        text = f"BSN: {number} " + "woord " * 200_000 + "\n"
        message.set_content(text, cte="quoted-printable")
    elif form == "header":
        message["X-Customer"] = "BSN " + number
        put(message, "Zie het onderwerp.\n", "nl", "7bit")
    elif form == "after-quoted":
        put(message, "Hallo,\n\nvia mail=\n\n", "nl", "quoted-printable")
        message["Comments"] = "BSN: " + number
    else:
        raise SystemExit(form)
    return message, named


FORMS = ["plain", "8bit", "qp", "qp-wrapped", "qp-equals", "base64", "alternative", "csv-attachment", "pdf-attachment", "picture-attachment", "related-picture", "forwarded", "header", "after-quoted"]
BIG = ["long-line", "long-qp-line"]


def main():
    out = Path(sys.argv[1])
    (out / "eml").mkdir(parents=True)
    truth = []
    mailbox = bytearray()
    count = 0
    for round_ in range(SCALE):
        for form in FORMS + (BIG if round_ == 0 else []):
            for language in TEXTS:
                number = bsn()
                message, named = make(form, language, number)
                raw = message.as_bytes()
                name = f"{count:04d}.eml"
                (out / "eml" / name).write_bytes(raw)
                mailbox += b"From sender@example.org Mon Dec 28 10:00:00 2026\n" + raw.replace(b"\r\n", b"\n") + b"\n"
                truth.append({"file": name, "form": form, "language": language, "named": named})
                count += 1
                if form in ("plain", "header", "qp-equals", "after-quoted", "long-line", "long-qp-line", "forwarded") and language != "en":
                    break
    (out / "mbox").write_bytes(bytes(mailbox))
    (out / "truth.json").write_text(json.dumps(truth))
    print(count, "mails")


if __name__ == "__main__":
    main()
