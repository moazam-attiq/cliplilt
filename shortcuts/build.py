"""Makes the ClipLilt Send and Receive Shortcuts, ready to share.

Run on a Mac: python3 shortcuts/build.py
Files go to target/shortcuts. Apple signs them, so it receives a copy. They
hold no address or token: each one asks for those when it is added.
"""

import plistlib
import subprocess
import time
import uuid
from pathlib import Path

OUT = Path(__file__).resolve().parent.parent / "target" / "shortcuts"
QUESTION = "Paste the value you copied from the ClipLilt setup page."


class Shortcut:
    def __init__(self):
        self.actions = []

    def add(self, kind, output=None, **parameters):
        """Adds an action and returns a reference to its result."""
        made = {"Type": "ActionOutput", "OutputName": output, "OutputUUID": str(uuid.uuid4()).upper()}
        if output:
            parameters |= {"UUID": made["OutputUUID"], "CustomOutputName": output}
        self.actions.append(
            {
                "WFWorkflowActionIdentifier": f"is.workflow.actions.{kind}",
                "WFWorkflowActionParameters": parameters,
            }
        )
        return made

    def connection(self):
        """The import question fills the first action with "<address> <token>"."""
        self.add("comment", WFCommentActionText="Keep the text below private. It gives access to your clipboard.")
        value = self.add("gettext", "Setup Value", WFTextActionText="")
        parts = self.add("text.split", "Parts", text=attach(value), WFTextSeparator="Spaces")
        address = self.add("getitemfromlist", "Address", WFInput=attach(parts), WFItemSpecifier="First Item")
        token = self.add("getitemfromlist", "Token", WFInput=attach(parts), WFItemSpecifier="Last Item")
        return address, token

    def field(self, reply, key):
        name = key.capitalize()
        return self.add("getvalueforkey", name, WFInput=attach(reply), WFDictionaryKey=key, WFGetDictionaryValueType="Value")

    def show_error(self, reply, otherwise=None):
        """The Mac's refusals look like normal replies, so they are shown here."""
        problem = self.field(reply, "error")
        block = {"GroupingIdentifier": str(uuid.uuid4()).upper()}
        has_any_value = 100
        condition = {"Type": "Variable", "Variable": attach(problem)}
        self.add("conditional", WFControlFlowMode=0, WFCondition=has_any_value, WFInput=condition, **block)
        self.add("alert", WFAlertActionTitle="ClipLilt", WFAlertActionMessage=text(problem), WFAlertActionCancelButtonShown=False)
        if otherwise:
            self.add("conditional", WFControlFlowMode=1, **block)
            otherwise()
        self.add("conditional", WFControlFlowMode=2, **block)

    def workflow(self):
        kinds = [a["WFWorkflowActionIdentifier"] for a in self.actions]
        return {
            "WFWorkflowActions": self.actions,
            "WFWorkflowImportQuestions": [
                {
                    "ActionIndex": kinds.index("is.workflow.actions.gettext"),
                    "Category": "Parameter",
                    "ParameterKey": "WFTextActionText",
                    "Text": QUESTION,
                    "DefaultValue": "",
                }
            ],
            "WFWorkflowClientVersion": "1146.14",
            "WFWorkflowMinimumClientVersion": 900,
            "WFWorkflowMinimumClientVersionString": "900",
            "WFWorkflowIcon": {"WFWorkflowIconStartColor": 463140863, "WFWorkflowIconGlyphNumber": 59511},
            "WFWorkflowInputContentItemClasses": [],
            "WFWorkflowTypes": [],
        }


def attach(result):
    return {"Value": result, "WFSerializationType": "WFTextTokenAttachment"}


def text(result=None, after=""):
    value = {"string": after}
    if result:
        value = {"string": "\ufffc" + after, "attachmentsByRange": {"{0, 1}": result}}
    return {"Value": value, "WFSerializationType": "WFTextTokenString"}


def dictionary(key, result):
    item = {"WFItemType": 0, "WFKey": text(after=key), "WFValue": text(result)}
    return {"Value": {"WFDictionaryFieldValueItems": [item]}, "WFSerializationType": "WFDictionaryFieldValue"}


def send():
    s = Shortcut()
    address, token = s.connection()
    clipboard = s.add("getclipboard", "Clipboard")
    plain = s.add("detect.text", "Text", WFInput=attach(clipboard))
    reply = s.add(
        "downloadurl",
        "Reply",
        WFURL=text(address, "/push"),
        WFHTTPMethod="POST",
        ShowHeaders=True,
        WFHTTPHeaders=dictionary("Authorization", token),
        WFHTTPBodyType="JSON",
        WFJSONValues=dictionary("text", plain),
    )
    s.show_error(reply)
    return s.workflow()


def receive():
    s = Shortcut()
    address, token = s.connection()
    reply = s.add(
        "downloadurl",
        "Reply",
        WFURL=text(address, "/pull"),
        WFHTTPMethod="GET",
        ShowHeaders=True,
        WFHTTPHeaders=dictionary("Authorization", token),
    )
    s.show_error(reply, lambda: s.add("setclipboard", WFInput=attach(s.field(reply, "text"))))
    return s.workflow()


def sign(unsigned, signed):
    """Apple's signing service often fails and then accepts the same file."""
    signed.unlink(missing_ok=True)
    command = ["shortcuts", "sign", "--mode", "anyone", "--input", unsigned, "--output", signed]
    for _ in range(6):
        result = subprocess.run(command, capture_output=True, text=True)
        if result.returncode == 0 and signed.exists():
            return
        print("Apple's signing service failed, trying again...")
        time.sleep(3)
    raise SystemExit(result.stderr)


if __name__ == "__main__":
    OUT.mkdir(parents=True, exist_ok=True)
    for name, workflow in {"ClipLilt Send": send(), "ClipLilt Receive": receive()}.items():
        unsigned, signed = OUT / f"{name}.unsigned.shortcut", OUT / f"{name}.shortcut"
        unsigned.write_bytes(plistlib.dumps(workflow, fmt=plistlib.FMT_BINARY))
        sign(unsigned, signed)
        unsigned.unlink()
        print("Made", signed)
