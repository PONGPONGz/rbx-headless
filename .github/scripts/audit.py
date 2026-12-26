"""Run `cargo audit --json` and emit GitHub Actions warnings for High/Critical/Unknown CVEs."""

from __future__ import annotations

import json
import math
import os
import subprocess
import sys
from dataclasses import dataclass

_AV = {"N": 0.85, "A": 0.62, "L": 0.55, "P": 0.2}
_AC = {"L": 0.77, "H": 0.44}
_PR_U = {"N": 0.85, "L": 0.62, "H": 0.27}
_PR_C = {"N": 0.85, "L": 0.68, "H": 0.50}
_UI = {"N": 0.85, "R": 0.62}
_CIA = {"N": 0.0, "L": 0.22, "H": 0.56}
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


def _classify_severity(advisory: dict) -> tuple[str, float | None]:
    score = cvss3_base_score(advisory.get("cvss"))
    if score is None:
        return "UNKNOWN", None
    if score >= 9.0:
        return "CRITICAL", score
    if score >= 7.0:
        return "HIGH", score
    if score >= 4.0:
        return "MEDIUM", score
    if score > 0.0:
        return "LOW", score
    return "NONE", score


def _escape_command_data(text: str) -> str:
    return text.replace("%", "%25").replace("\r", "%0D").replace("\n", "%0A")


def _escape_markdown_cell(text: str) -> str:
    return (
        text.replace("\r\n", " ")
        .replace("\r", " ")
        .replace("\n", " ")
        .replace("|", "\\|")
    )


@dataclass(frozen=True)
class Finding:
    id: str
    package: str
    version: str
    title: str
    url: str
    patched: str
    severity: str
    score: float | None

    @property
    def score_label(self) -> str:
        return f"CVSS {self.score:.1f}" if self.score is not None else "unrated"

    def summary_line(self) -> str:
        return (
            f"{self.id} in {self.package} {self.version} ({self.score_label}): "
            f"{self.title} (patched: {self.patched})"
        )

    def warning_command(self) -> str:
        parts = [self.summary_line()]
        if self.url:
            parts.append(self.url)
        message = _escape_command_data(" ".join(parts))
        title = _escape_command_data(f"Cargo Audit ({self.severity})")
        return f"::warning title={title}::{message}"

    def log_line(self) -> str:
        return f"[{self.severity}] {self.summary_line()}"

    def markdown_row(self) -> str:
        score_cell = f"{self.score:.1f}" if self.score is not None else "unrated"
        cells = (
            self.severity,
            score_cell,
            _escape_markdown_cell(self.id),
            _escape_markdown_cell(self.package),
            _escape_markdown_cell(self.version),
            _escape_markdown_cell(self.patched),
            _escape_markdown_cell(self.title),
        )
        return "| " + " | ".join(cells) + " |"


@dataclass(frozen=True)
class AuditResult:
    warning_findings: tuple[Finding, ...]
    other_findings: tuple[Finding, ...]
    output_lines: tuple[str, ...]
    summary_markdown: str

    @property
    def total_count(self) -> int:
        return len(self.warning_findings) + len(self.other_findings)


def _extract_vulnerabilities(report: object) -> list[dict]:
    if not isinstance(report, dict) or "vulnerabilities" not in report:
        raise ValueError("Missing 'vulnerabilities' field in cargo audit report")
    vulns = report["vulnerabilities"]
    if isinstance(vulns, dict):
        items = vulns.get("list")
    elif isinstance(vulns, list):
        items = vulns
    else:
        items = None
    if not isinstance(items, list) or not all(isinstance(item, dict) for item in items):
        raise ValueError("Malformed 'vulnerabilities' list in cargo audit report")
    return items


def _build_finding(entry: dict) -> Finding:
    advisory = entry.get("advisory") if isinstance(entry.get("advisory"), dict) else {}
    package = entry.get("package") if isinstance(entry.get("package"), dict) else {}
    versions = entry.get("versions") if isinstance(entry.get("versions"), dict) else {}
    patched = versions.get("patched")
    if isinstance(patched, list) and patched:
        patched_str = ", ".join(str(v) for v in patched)
    else:
        patched_str = "no patched version listed"
    severity, score = _classify_severity(advisory)
    return Finding(
        id=str(advisory.get("id") or "UNKNOWN"),
        package=str(package.get("name") or advisory.get("package") or "unknown"),
        version=str(package.get("version") or "unknown"),
        title=str(advisory.get("title") or ""),
        url=str(advisory.get("url") or ""),
        patched=patched_str,
        severity=severity,
        score=score,
    )


def render_audit(report: object) -> AuditResult:
    """Parse a `cargo audit --json` report into warnings, log lines, and step summary markdown."""
    warning_findings: list[Finding] = []
    other_findings: list[Finding] = []
    for entry in _extract_vulnerabilities(report):
        finding = _build_finding(entry)
        if finding.severity in _WARNING_SEVERITIES:
            warning_findings.append(finding)
        else:
            other_findings.append(finding)

    summary_lines = ["## Cargo Audit Summary", ""]
    if not warning_findings and not other_findings:
        output_lines = ["cargo audit: no vulnerabilities found in Cargo.lock."]
        summary_lines.append("No known vulnerabilities found in `Cargo.lock`.")
    else:
        output_lines = [
            f"cargo audit: {len(warning_findings)} High/Critical/Unknown, "
            f"{len(other_findings)} Low/Medium vulnerabilities found."
        ]
        output_lines.extend(f.warning_command() for f in warning_findings)
        output_lines.extend(f.log_line() for f in other_findings)

        summary_lines.append(
            f"Detected **{len(warning_findings)}** High/Critical/Unknown and "
            f"**{len(other_findings)}** Low/Medium vulnerabilities."
        )
        summary_lines.append("")
        summary_lines.append("| Severity | Score | ID | Package | Version | Patched | Title |")
        summary_lines.append("| --- | --- | --- | --- | --- | --- | --- |")
        summary_lines.extend(f.markdown_row() for f in (*warning_findings, *other_findings))

    return AuditResult(
        warning_findings=tuple(warning_findings),
        other_findings=tuple(other_findings),
        output_lines=tuple(output_lines),
        summary_markdown="\n".join(summary_lines) + "\n",
    )


def _forward_failure(proc: subprocess.CompletedProcess[str], reason: str) -> int:
    if proc.stderr:
        sys.stderr.write(proc.stderr)
    else:
        if proc.stdout:
            sys.stderr.write(proc.stdout)
            if not proc.stdout.endswith("\n"):
                sys.stderr.write("\n")
        if reason:
            sys.stderr.write(reason + "\n")
    return proc.returncode or 1


def main() -> int:
    proc = subprocess.run(
        ["cargo", "audit", "--json"],
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        check=False,
    )
    try:
        report = json.loads(proc.stdout)
        result = render_audit(report)
    except (json.JSONDecodeError, ValueError) as exc:
        return _forward_failure(proc, f"cargo audit failed: {exc}")

    if proc.returncode not in (0, 1) or (proc.returncode != 0 and result.total_count == 0):
        return _forward_failure(
            proc,
            f"cargo audit exited with status {proc.returncode} without reporting vulnerabilities",
        )

    for line in result.output_lines:
        print(line)

    summary_path = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary_path:
        with open(summary_path, "a", encoding="utf-8") as fh:
            fh.write(result.summary_markdown)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
