# Security

Please report a security problem privately, with "Report a vulnerability" on the Security page of this repository, and not in a public issue.

What EngineX promises:

- It accepts no connections from other computers. Its ports are open on `127.0.0.1` only.
- While its window shows numbers, a website can learn that EngineX is open, and nothing about the computer. After that, only the website that is connected gets an answer.
- A website is connected only when the person has typed the numbers there. They work once, they change after five wrong ones, and every wrong one makes the next answer slower.
- A job can read the files of its own server and the links inside the job. It cannot read files of the computer.
- The key for the server is kept in a file that only the person at the computer can read.

Pages run in the browser's own safe room. A server that somebody connects to is still trusted to send pages and to use the computer's time.
