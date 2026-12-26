"""Run `cargo audit --json` and emit GitHub Actions warnings for High/Critical/Unknown CVEs."""

from __future__ import annotations

import json
import math
import os
import subprocess
import sys

_AV = {"N": 0.85, "A": 0.62, "L": 0.55, "P": 0.2}
_AC = {"L": 0.77, "H": 0.44}
_PR_U = {"N": 0.85, "L": 0.62, "H": 0.27}
_PR_C = {"N": 0.85, "L": 0.68, "H": 0.50}
_UI = {"N": 0.85, "R": 0.62}
_CIA = {"N": 0.0, "L": 0.22, "H": 0.56}
_KNOWN_SEVERITIES = {"NONE", "LOW", "MEDIUM", "HIGH", "CRITICAL"}
_WARNING_SEVERITIES = {"HIGH", "CRITICAL", "UNKNOWN"}


def _roundup(value: float) -> float:
    return math.ceil(round(value * 100000) / 10000) / 10.0


def cvss3_base_score(vector: str | None) -> float | None:
    """Compute a CVSS v3.0 / v3.1 base score from a vector string."""
    if not isinstance(vector, str):
        return None
    parts = vector.strip().split("/")
    if not parts or parts[0] not in ("CVSS:3.0", "CVSS:3.1"):
        return None
    metrics: dict[str, str] = {}
    for item in parts[1:]:
        if ":" not in item:
            return None
        key, val = item.split(":", 1)
        metrics[key] = val
    try:
        scope = metrics["S"]
        if scope not in ("U", "C"):
            return None
        av = _AV[metrics["AV"]]
        ac = _AC[metrics["AC"]]
        pr = (_PR_C if scope == "C" else _PR_U)[metrics["PR"]]
        ui = _UI[metrics["UI"]]
        c = _CIA[metrics["C"]]
        i = _CIA[metrics["I"]]
        a = _CIA[metrics["A"]]
    except KeyError:
        return None
    iss = 1.0 - ((1.0 - c) * (1.0 - i) * (1.0 - a))
    if scope == "U":
        impact = 6.42 * iss
    else:
        impact = 7.52 * (iss - 0.029) - 3.25 * (iss - 0.02) ** 15
    if impact <= 0.0:
        return 0.0
    exploitability = 8.22 * av * ac * pr * ui
    if scope == "U":
        return _roundup(min(impact + exploitability, 10.0))
    return _roundup(min(1.08 * (impact + exploitability), 10.0))


def classify_severity(advisory: dict) -> tuple[str, float | None]:
    """Return (severity_label, numeric_score_or_none) for a RustSec advisory."""
    score = cvss3_base_score(advisory.get("cvss"))
    if score is not None:
        if score >= 9.0:
            return "CRITICAL", score
        if score >= 7.0:
            return "HIGH", score
        if score >= 4.0:
            return "MEDIUM", score
        if score > 0.0:
            return "LOW", score
        return "NONE", score
    raw = advisory.get("severity")
    if isinstance(raw, str) and raw.upper() in _KNOWN_SEVERITIES:
        return raw.upper(), None
    return "UNKNOWN", None


def _extract_vulnerabilities(report: dict) -> list[dict]:
    vulns = report.get("vulnerabilities")
    if isinstance(vulns, dict):
        items = vulns.get("list")
        return items if isinstance(items, list) else []
    if isinstance(vulns, list):
        return vulns
    return []


def evaluate_report(report: dict) -> tuple[list[dict], list[dict]]:
    """Split vulnerabilities into (high_or_above_or_unknown, other)."""
    high_or_above: list[dict] = []
    other: list[dict] = []
    for entry in _extract_vulnerabilities(report):
        advisory = entry.get("advisory") or {}
        package = entry.get("package") or {}
        versions = entry.get("versions") or {}
        patched = versions.get("patched")
        if isinstance(patched, list) and patched:
            patched_str = ", ".join(str(v) for v in patched)
        elif advisory.get("solution"):
            patched_str = str(advisory["solution"])
        else:
            patched_str = "no patched version listed"
        severity, score = classify_severity(advisory)
        finding = {
            "id": str(advisory.get("id") or "UNKNOWN"),
            "package": str(package.get("name") or advisory.get("package") or "unknown"),
            "version": str(package.get("version") or "unknown"),
            "title": str(advisory.get("title") or ""),
            "url": str(advisory.get("url") or ""),
            "patched": patched_str,
            "severity": severity,
            "score": score,
        }
        if severity in _WARNING_SEVERITIES or (score is not None and score >= 7.0):
            high_or_above.append(finding)
        else:
            other.append(finding)
    return high_or_above, other


def _escape_command_data(text: str) -> str:
    return text.replace("%", "%25").replace("\r", "%0D").replace("\n", "%0A")


def format_warning(finding: dict) -> str:
    """Format a finding as a GitHub Actions warning workflow command."""
    score_str = f"CVSS {finding['score']:.1f}" if finding["score"] is not None else "unrated"
    parts = [
        f"{finding['id']} in {finding['package']} {finding['version']} ({score_str}): {finding['title']}",
        f"(patched: {finding['patched']})",
    ]
    if finding["url"]:
        parts.append(finding["url"])
    message = _escape_command_data(" ".join(parts))
    title = _escape_command_data(f"Cargo Audit ({finding['severity']})")
    return f"::warning title={title}::{message}"


def _write_step_summary(high_or_above: list[dict], other: list[dict]) -> None:
    summary_path = os.environ.get("GITHUB_STEP_SUMMARY")
    if not summary_path:
        return
    lines = ["## Cargo Audit Summary", ""]
    if not high_or_above and not other:
        lines.append("No known vulnerabilities found in `Cargo.lock`.")
    else:
        lines.append(
            f"Detected **{len(high_or_above)}** High/Critical/Unknown and **{len(other)}** Low/Medium vulnerabilities."
        )
        lines.append("")
        lines.append("| Severity | Score | ID | Package | Version | Patched | Title |")
        lines.append("| --- | --- | --- | --- | --- | --- | --- |")
        for f in high_or_above + other:
            score_str = f"{f['score']:.1f}" if f["score"] is not None else "unrated"
            title = f["title"].replace("|", "\\|").replace("\n", " ")
            lines.append(
                f"| {f['severity']} | {score_str} | {f['id']} | {f['package']} | {f['version']} | {f['patched']} | {title} |"
            )
    with open(summary_path, "a", encoding="utf-8") as fh:
        fh.write("\n".join(lines) + "\n")


def main(argv: list[str] | None = None) -> int:
    _ = argv
    proc = subprocess.run(
        ["cargo", "audit", "--json"],
        capture_output=True,
        text=True,
        check=False,
    )
    try:
        report = json.loads(proc.stdout)
    except json.JSONDecodeError:
        if proc.stderr:
            sys.stderr.write(proc.stderr)
        if proc.stdout:
            sys.stderr.write(proc.stdout)
        return proc.returncode or 1

    if not isinstance(report, dict):
        sys.stderr.write("Unexpected non-object JSON from cargo audit\n")
        return proc.returncode or 1

    high_or_above, other = evaluate_report(report)
    if not high_or_above and not other:
        print("cargo audit: no vulnerabilities found in Cargo.lock.")
    else:
        print(
            f"cargo audit: {len(high_or_above)} High/Critical/Unknown, {len(other)} Low/Medium vulnerabilities found."
        )
        for finding in high_or_above:
            print(format_warning(finding))
        for finding in other:
            score_str = f"CVSS {finding['score']:.1f}" if finding["score"] is not None else "unrated"
            print(
                f"[{finding['severity']}] {finding['id']} in {finding['package']} {finding['version']} "
                f"({score_str}): {finding['title']} (patched: {finding['patched']})"
            )

    _write_step_summary(high_or_above, other)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
