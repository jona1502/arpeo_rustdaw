import type { Metadata } from "next";
import { Geist, Geist_Mono } from "next/font/google";
import { Footer } from "@/components/site/footer";
import { Header } from "@/components/site/header";
import "./globals.css";

const geistSans = Geist({
  variable: "--font-geist-sans",
  subsets: ["latin"],
});

const geistMono = Geist_Mono({
  variable: "--font-geist-mono",
  subsets: ["latin"],
});

export const metadata: Metadata = {
  title: { default: "rustdaw", template: "%s | rustdaw" },
  description: "rustdaw ist eine DAW für Linux, geschrieben in Rust.",
};

export default function RootLayout({ children }: LayoutProps<"/">) {
  return (
    <html
      lang="de"
      className={`dark ${geistSans.variable} ${geistMono.variable} h-full antialiased`}
    >
      <body className="min-h-full flex flex-col">
        <Header />
        <main
          id="inhalt"
          className="mx-auto w-full max-w-6xl flex-1 px-6 py-12"
        >
          {children}
        </main>
        <Footer />
      </body>
    </html>
  );
}
