// Generated from linux-command reference docs; Linux-only.
export default {
  name: "mkcert",
  description: "Tool for generating self-signed certificates",
  options: [
    { name: "-cert-file", description: "Custom certificate output path", args: { name: "FILE" } },
    { name: "-key-file", description: "Custom key output path", args: { name: "FILE" } },
    { name: "-p12-file", description: "Custom PKCS#12 file output path", args: { name: "FILE" } },
    { name: "-client", description: "Generate a certificate for client authentication" },
    { name: "-ecdsa", description: "Generate a certificate using an ECDSA (elliptic curve) key" },
    { name: "-pkcs12", description: "Generate a \".p12\" PKCS #12 file (also recognized as \".pfx\") containing the cert and key" },
    { name: "-csr", description: "Generate a certificate from a CSR (certificate signing request); conflicts with all flags and arguments except -install and -cert-file", args: { name: "CSR" } },
  ],
};
