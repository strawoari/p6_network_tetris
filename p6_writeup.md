# P6 Network Tetris

## Common

Sending messages: we don't allow servers and clients to send strings directly, we ask them to create a Rust enum and use `.to_string()` to convert them into strings. We think this is a good habit that prevents potential mistakes.

From web socket to raw TCP: at first, we wanted to use web socket. Because it is based on messages, meaning it is easier to handle with. And more importantly it is mentioned on lecture and looks very cool. But later, we are told that web socket is not allow in this project. So, we changed it to raw TCP.

## Async server

When a async server (main task) is launched, it will

1. Listen to a port
2. Whenever a client connects, it will spawn a tokio task (handle-socket tasks) to deal with the communication with this client
3. This spawned task won't hold the sending and receiving ends of TCP stream (we used web socket in the initial version). It will spawn another tokio task (relay task), which relays all the messages sent to client. The purpose of relaying is to prevent ticker (a tokio task to deal with game matches) being blocked. That is: if we have a client whose network is very bad, and the buffer for TCP stream is full, the ticker will be blocked and it cannot keep the tick rate (60 frames / sec by default).
4. When a client wants to match, it will add itself into a waiting list, and try to pair a opponent. If pair (`try_pair()` returns a `Result`) not success, it means this player is p1 and wait for a opponent. On the other hand, if pair succeeded, it means this player is p2. p2 will spawn a new task(game-match task) which deal with ticking, receiving/sending messages (relayed by handle-socket tasks) from/to clients, updating board, etc. When game-match tasks end, match results will be used for leaderboard update and be sent to clients.

![async server](async_server.png)

So, if we have n clients, in which m are in game matches. Then the total number of tasks is $1 + 2*n + m/2$, where

- 1: main server, only listen to port and spawn handle socket tasks
- 2*n: n handle-socket tasks + n relay tasks
- m/2: m/2 game matches tasks

## Multi threaded server

Our multithreaded server behave almost same as async server. There are only 2 differences: 1. we removed relay layer; 2. we don't spawn a game match thread for each game match, but uses a thread pool. Both decision are made on the fact that threads are heavier than tasks.

1. Delete relay layer: we think the overhead of spawning a lot of threads is much more severe than blocked by clients. So we removed the relay thread. Our multithreaded server can deal with more clients now.
2. Instead of spawning a thread for each game match, we spawn a fixed number (8 by default) of workers (we call them tickers), and every time a game match starts, the match itself will be sent to the ticker with least workload. And when the match ends, ticker will update leaderboard in its thread and send the result to clients.

So, if we have n clients, in which m are in game matches. Then the total number of threads is only $1 + n + 8$, where

- 1: main server, only listen to port and spawn handle socket tasks
- n: n handle-socket tasks
- 8: number of tickers

Notice it is not related to m anymore. Which releases the burden of our multi-threaded server.

## Load generator

Our multiplayer bot spawns 8 threads. If we use our multiplayer bot in load generator and launch 1000 clients, it will spawn 8000 threads! That's not a test for sever, but a test for client. So, I wrote a super light client:

1. If not in a game match, it has MATCH_RATIO (default: 0.9) chance asking for a game match and have 1-MATCH_RATIO chance asking for leaderboard.
2. If in a game match, it will receive messages. When it received a message, it will randomly reply an action.
3. When game ends, it will sleep for a random number of seconds (gaussian distribution, default: $\mathcal{N}(50, 10) ms$).

These clients are super light-weight because each of them is a tokio task rather than a thread.
