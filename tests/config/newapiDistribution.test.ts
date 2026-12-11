import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";
import { parse } from "yaml";

describe("NewAPI distribution attribution", () => {
  it("points users at the archive that the MSI actually installs", () => {
    const about = readFileSync(
      resolve(process.cwd(), "src/components/settings/AboutSection.tsx"),
      "utf8",
    );
    expect(about).toContain("newapi/newapi-source.tar.gz");
    expect(about).not.toContain("newapi/source/");
    expect(about).toContain("https://github.com/QuantumNous/new-api");
    expect(about).toContain("Frontend design and development by New API");
  });

  it("checks the installed MSI source offer and exercises the packaged runtime", () => {
    const workflow = parse(
      readFileSync(
        resolve(process.cwd(), ".github/workflows/newapi-package-check.yml"),
        "utf8",
      ),
    ) as { jobs?: Record<string, { steps?: Array<{ run?: string }> }> };
    const text = JSON.stringify(workflow.jobs);
    expect(text).toContain("node_modules/");
    expect(text).toContain("THIRD-PARTY-LICENSES.md");
    expect(text).toContain("BUILD-MANAGED-NEWAPI.ps1");
    expect(text).toContain(
      "local_staged_candidate_probe_keeps_product_gate_closed",
    );
    expect(text).toContain("Start-And-Force-Exit");
  });
});
