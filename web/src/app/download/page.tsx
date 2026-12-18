import type { Metadata } from "next";

export const metadata: Metadata = { title: "Download" };

export default function DownloadPage() {
  return (
    <div className="space-y-4">
      <h1 className="text-3xl font-semibold tracking-tight">Download</h1>
      <p className="text-muted-foreground">
        rustdaw ist noch nicht veröffentlicht. Das AUR Paket für Arch und
        CachyOS folgt, sobald die erste Beta steht.
      </p>
    </div>
  );
}
