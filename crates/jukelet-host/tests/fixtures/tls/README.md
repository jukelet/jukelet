# Certificates for the tests of the stream proxy

An authority and a server certificate for `127.0.0.1` signed by it, valid until 2126, made once with OpenSSL 3.6 on
2026-12-01 for the tests only: the tests trust `authority.der` and serve `server.der` with `server-key.der`. Nothing
else trusts them, and the key protects nothing.

```sh
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -keyout ca.key -out ca.pem -days 36500 \
  -subj "/CN=Jukelet test authority" -addext "basicConstraints=critical,CA:TRUE" -addext "keyUsage=critical,keyCertSign"
openssl req -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -keyout server.key -out server.csr -subj "/CN=127.0.0.1"
printf 'basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature\n' > ext.cnf
printf 'extendedKeyUsage=serverAuth\nsubjectAltName=IP:127.0.0.1\n' >> ext.cnf
openssl x509 -req -in server.csr -CA ca.pem -CAkey ca.key -CAcreateserial -out server.pem -days 36500 -extfile ext.cnf
openssl x509 -in ca.pem -outform DER -out authority.der
openssl x509 -in server.pem -outform DER -out server.der
openssl pkcs8 -topk8 -nocrypt -in server.key -outform DER -out server-key.der
```
