// Input: gh api --paginate --slurp repos/OWNER/REPO/releases
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

interface GitHubRelease {
    tag_name: string;
    draft: boolean;
    prerelease: boolean;
    published_at: string | null;
    html_url: string;
    body: string | null;
    assets: { name: string; browser_download_url: string }[];
}

interface Release {
    version: string;
    build: number;
    changelog: string;
    url: string;
    date: number;
    download_url?: string;
}

const versionTag = /^v?([0-9]+)\.([0-9]+)(?:\.([0-9]+))?(?:[-+][0-9A-Za-z.+-]+)?$/;

function latestReleases(pages: GitHubRelease[][]) {
    const channels: Record<"release" | "dev", Release | null> = { release: null, dev: null };

    for (const page of pages) {
        for (const row of page) {
            if (row.draft || !row.published_at || !row.html_url) {
                continue;
            }

            const match = versionTag.exec(row.tag_name);
            if (!match) {
                continue;
            }

            const channel = row.prerelease ? "dev" : "release";
            const current = channels[channel];
            const date = Math.floor(Date.parse(row.published_at) / 1000);
            if (!Number.isFinite(date)) {
                throw new Error(`Invalid publication date for ${row.tag_name}`);
            }

            if (current && current.date >= date) {
                continue;
            }

            // Older tags omit the patch number. Match versionCode in app/build.gradle.
            const [, major, minor, patch = "0"] = match;
            const apk = row.assets.find(asset => asset.name.toLowerCase().endsWith(".apk"));
            channels[channel] = {
                version: row.tag_name.replace(/^v/, ""),
                build: Number(major) * 10000 + Number(minor) * 100 + Number(patch),
                changelog: row.body ?? "",
                url: row.html_url,
                date,
                download_url: apk?.browser_download_url,
            };
        }
    }

    if (!channels.release) {
        throw new Error("No published stable release found");
    }

    return channels;
}

const site = process.argv[2];
if (!site) {
    throw new Error("Usage: node generate-releases.ts <site-directory>");
}

const channels = latestReleases(JSON.parse(readFileSync(0, "utf8")));
const listing = JSON.stringify(channels, null, 2) + "\n";
const android = JSON.stringify({ latest: channels.release }, null, 2) + "\n";

const api = join(site, "api");
mkdirSync(api, { recursive: true });
writeFileSync(join(api, "releases.json"), listing);
writeFileSync(join(api, "releases"), listing); // Legacy URL
writeFileSync(join(site, "app_version.json"), android);
