import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

interface GitHubRelease {
    tag_name: string;
    published_at: string | null;
    html_url: string;
    body: string | null;
}

const site = process.argv[2];
if (!site) {
    throw new Error("Usage: node generate-releases.ts <site-directory>");
}

const release: GitHubRelease = JSON.parse(readFileSync(0, "utf-8"));
const versionTag = /^v?([0-9]+)\.([0-9]+)(?:\.([0-9]+))?(?:[-+][0-9A-Za-z.+-]+)?$/;
const match = versionTag.exec(release.tag_name);
if (!match) {
    throw new Error(`Invalid release tag: ${release.tag_name}`);
}

const date = Date.parse(release.published_at ?? "");
if (!Number.isFinite(date) || !release.html_url) {
    throw new Error(`Invalid publication date or URL for ${release.tag_name}`);
}

// Older tags omit the patch number. Match versionCode in app/build.gradle.
const [, major, minor, patch = "0"] = match;
const latest = {
    version: release.tag_name.replace(/^v/, ""),
    build: Number(major) * 10000 + Number(minor) * 100 + Number(patch),
    changelog: release.body ?? "",
    url: release.html_url,
    date: Math.floor(date / 1000),
};

writeFileSync(join(site, "app_version.json"), JSON.stringify({ latest }, null, 2) + "\n");
