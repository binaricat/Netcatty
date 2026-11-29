// Generated from linux-command reference docs; Linux-only.
export default {
  name: "rpmverify",
  description: "Verify the correctness of installed RPM packages",
  options: [
    { name: "-Va", description: "Verify all packages" },
    { name: "-V", description: "Verify the specified package", args: { name: "软件包" } },
    { name: "--nomd5", description: "Do not verify the package's md5 digest" },
  ],
};
