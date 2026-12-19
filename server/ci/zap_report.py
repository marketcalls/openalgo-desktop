"""CI (server.yml, server-web-scan): fail on any high-risk finding of the
OWASP ZAP baseline scan, list the rest (docs/server-build.md, W12).

    python3 -I server/ci/zap_report.py zap-report.json
"""

import json
import sys

RISK = {"3": "High", "2": "Medium", "1": "Low", "0": "Informational"}


def main(path):
    with open(path, encoding="utf-8") as f:
        report = json.load(f)
    high = 0
    for site in report.get("site", []):
        for alert in site.get("alerts", []):
            risk = RISK.get(str(alert.get("riskcode")), "?")
            count = alert.get("count") or len(alert.get("instances", []))
            line = f"{risk}: {alert.get('name')} (plugin {alert.get('pluginid')}, {count} instances)"
            if risk == "High":
                high += 1
                print(f"::error::ZAP {line}")
            else:
                print(line)
    print(f"High-risk findings: {high}")
    return 1 if high else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1]))
