# Security

Please report a security problem privately, with "Report a vulnerability" on the Security page of this repository, and not in a public issue.

What EngineX promises:

- It accepts no connections from other computers. Its ports are open on `127.0.0.1` only.
- A website can only learn that EngineX is open when it belongs to the server that EngineX is connected to.
- A job can read the files of its own server and the links inside the job. It cannot read files of the computer.
- The key for the server is kept in a file that only the person at the computer can read.

Pages run in the browser's own safe room. A server that somebody connects to is still trusted to send pages and to use the computer's time.
