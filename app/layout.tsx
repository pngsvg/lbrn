import type { Metadata } from "next";
import { bodyFont } from "@/lib/fonts";
import "./globals.css";

export const metadata: Metadata = {
  title: "Starter Workspace",
  description:
    "A ready-to-run Next.js workspace with an interactive project checklist.",
  openGraph: {
    title: "Starter Workspace",
    description:
      "A ready-to-run Next.js workspace with an interactive project checklist.",
  },
};

export default function RootLayout({
  children,
}: Readonly<{
  children: React.ReactNode;
}>) {
  return (
    <html lang="en">
      <body
        className={`${bodyFont.className} min-h-screen bg-slate-50 text-slate-900 antialiased selection:bg-blue-100 selection:text-blue-900`}
      >
        {children}
      </body>
    </html>
  );
}
