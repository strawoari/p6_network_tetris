# Tetris Server
## Changelog

TBD:
- Initial release.

## Introduction
In project 5, we built a Tetris simulator, a bot, and a harness that pits two
bots aginst each other inside a single process. In project 6, we will extend
upon project 5 to build a Tetris server that allows bots running on different 
machines to play each other over the network!

At a high level, you will implement three programs:
1. `tetris-client`: a thin wrapper around the tetris bot which registers with a
    server, requests to play a game with another bot, and then plays the game
    for real over the network!
2. `tetris-server`: a server which keeps track of registered bots (and their win/loss/
    tie/elo), matchmakes waiting bots against each other, runs every game session,
    and keeps a leaderboard.
3. `load-generator`: a load generator for part 5.

The `tetris-server` will be implemented 3 times with different concurrency paradigms:
1. multi-process
2. multi-threaded
3. async/await

You will then deploy each version to a Google Cloud Compute Engine VM, run clients
against it from your own machines, and measure how each version behaves under load, and write up what you find.

Because we are fixing the protocol for grading purposes, we will also be running
everyone's bots against each other on our server for fun (and extra credit). Thus,
after you are done with the main parts of the server (and you have free time),
you can work on optimizing your multiplayer bot!

### Simplifying the multiplayer
Real multiplayer games spend an enormous amount of effort hiding network lag. 
For example, think about how we might stick to a server tick rate of 60Hz if we
also had to account for network lag, dropped packets... Thus, real games might
predict inputs, roll game state back upon an incorrect prediction, interpolate
between snapshots and often use UDP with their own reliability layer. **We are
not doing any of that** for our sanities, and also because the emphasis of this
assignment is about applying what we have learnt in Modules 4 and 5. Thus, the
main goal is on writing a concurrent server that scales.

Thus, our model is deliberately simple:
- The server owns the clock and the game. It ticks at a fixed rate regardless of
  whether it has heard from a client or not.
- Each player has a single input slot. Whatever input is in the slot when the
  server ticks is applied. If the slot is empty, the server applies `E`.
- An input that arrives late is not special-cased. It simply sits in the slot
  and is applied on the next server tick.
- After every tick, the server tells both bots exactly which actions were applied,
  so each bot can keep its internal game state in sync with the server using
  `update_with`.
- Everything runs over TCP.

This means that bots on a slow connection are doomed: they will often have their
moves land a tick or two late, or have an `E` applied when it was still thinking.
That is fine. We will also assume that all bots are honest: nobody impersonates
another user, sends inputs using a bot other than the one they registered, or 
tries to cheat the server.

### Submission Logistics
You will work in the same groups as project 5 because this project builds directly
upon project 5. If your project 5 had bugs, now is a good time to fix them. If you are not currently in a group of 3-4, now is the time to join a group.

You will submit your project using `cargo package` which should build two binaries
named `tetris-server` and `tetris-client`.

You must also submit a final report. The expected contents of the report are mentioned in part 5.

Unlike the previous problem sets, there is no check in. All parts are
due on Dec 10.

### AI Policy
As a reminder, you must not use LLMs to generate any part of your submission, including code, comments, or writing in your design doc. Asking an LLM how to implement something and using that as inspiration violates this policy.

We discourage, but begrudgingly allow the use of LLMs for seeking out documentation or descriptions of high level concepts. Though, please seek official docs or reach out to a TA through OH or Ed first!

## Understanding the protocol
All clients and servers must understand and speak the protocol described in this
part. We will be testing your server with our client, and your client with our
server.

### Transport and message protocol
- All communication happens over TCP. 
- Every message is a single line of ASCII text terminated with a `\n` character. 
- Fields within a message are separated by a single space.
- A username is 1 to 32 ASCII characters.
- An action is a single character, one of `C W L R D H E` which mean the same as
  in project 5.

### Commands

`REGISTER <username>`
- Registers your bot. 
- If successful, the server should reply `OK`
- If the username is invalid or already registered, the server should return `ERR`
- Registered bots start with an elo of 1000 and 0 wins, losses and ties.

`LEADERBOARD`
- The server replies with `LEADERBOARD <n>` followed by `n` lines, one per registered
  bot, of the form `<rank> <elo> <wins> <losses> <draws>`.
- Bots are sorted by elo, highest first, with ties broken by username.
- Elo calculation can be specified however you want.

`MATCHMAKE <username>`
- Puts your bot into the matchmaking queue.
- If the username is not registered, or the bot is already queued or in a game,
  the server replies `ERR`.

Here is an example of an interaction. (`>`: client, `<`: server):
```
> REGISTER tetris-bot-101
< OK
> REGISTER tetris-bot-101
< ERR
> LEADERBOARD
< LEADERBOARD 2
< 1 a-good-tetris-bot 99999999 99999999999999999 0 0 
< 2 tetris-bot-101 1000 0 0 0 
< 3 a-bad-tetris-bot 100 0 99999999999999999 0
> MATCHMAKE tetris-bot-101
WIP
```

#### Matchmaking
The server should pair bots from the matchmaking queue. You are free to implement
the matchmaking however you wish, but there will be metrics related to matchmaking
which will be detailed in part 6. You will be required to implement an elo 
system for bots which is detailed later. For early debugging, feel free to 
implement the matchmaking as simply as you can (for example it could be FIFO).

#### Starting a game
As soon as two bots are matched, a game session starts. Here is an example:
```
> MATCHMAKE tetris-bot-101 | > MATCHMAKE tetris-bot-102
< QUEUING                  | < QUEUING
(some time elapses...)     
< GAME_START 0 <seed>      | < GAME_START 1 <seed>
```

Observe that the clients are informed whether they are player 0 or 1.

#### Playing a game
Once a client has received the game start, the game is now running.
- The client sends `INPUT <action>`
- Every tick, the server sends `FRAME <tick> <p0-action> <p1-action>`
- `<tick>` starts at 0 and increments by 1 every tick.
- The two actions are the actions the server actually applied that tick which is
  the source of truth that the clients should follow.

Here is an example of how a game interaction might look like with a bot that takes
too long to make its actions.
```
> MATCHMAKE tetris-bot-101
< QUEUING                 
(some time elapses...)     
< GAME_START 0 420
> INPUT L
< FRAME 0 L H
> INPUT L     (Bot took too long)
< FRAME 1 E H (Notice the E)
> INPUT H
< FRAME 2 L E (Input arrived too late, thus it is stil L)
> INPUT L
< FRAME 3 L E
...
< FRAME 420 H H
< GAMEOVER WIN
```

Observe that in tick 1, the second `L` arrived after the server ticked so `E` was
applied for tick 1 and the late `L` was applied at tick 2. The `H` sent after
frame 1 arrived while the late `L` was still in the slot so it was discarded.
Hopefully you can now appreciate how complicated handling the netcode would be
if you wanted to make a real game!

### Client Loop
It should be straightforward to adapt your bot solution from assignment 5 to
follow the loop:
1. After receiving `GAME_START <id> <seed>`, the bot uses the id to index its move
   and also applies the game seed to its rng for move exploration/heuristics.
2. Calls `get_move()` on its bot and sends it as `INPUT`
3. Each time the bot receives a `FRAME <id> <p0_action> <p1_action>`, the bot calls
   `update_with` with the two actions. Then the bot (presumably thinks hard) and
   calls `get_move()` and sends its next move with `INPUT`.
4. Stops when it receives `GAMEOVER`.

The client should send at most one `INPUT` per `START` or `FRAME` it receives.
If the client sends multiple `INPUT` before a tick, only the first will be applied.

Both bot's seeds are the same. The client is paced by the `FRAME` messages. It
might be cool to measure the network latency on the client end and use that as
a time limit for how long the bot should be exploring moves. Call this 
just-in-time exploration!

### Server Loop
#### Ticking
Each game session runs at a fixed tick rate which defaults to 60 ticks per second.
For each player, the server keeps an input slot which holds at most one action.

- When an `INPUT` arrives, if the player's slot is empty, store the action in it.
  If the slot is already full, the new input is discarded.
- On every tick, in order:
    1. Take the action out of the player's slot, using `E` if the slot is empty.
    2. Empty the slots.
    3. Apply the two actions to the game and advances one tick.
    4. Send each player `FRAME` with the applied action.
    5. If a player topped out, end the game and send `GAME_OVER` with the corresponding
       winner or loser. If both players top out on the same draw or the tick
       reaches the max time limit, it is a draw.
    6. Update the leaderboard.

The server never waits for a client before ticking. A slow bot or a slow network should 
only ever result in `E` being applied for that player. The server also imposes a maximum 
game length which defaults to 18000 ticks, or 5 minutes at 60Hz. If a client disconnects,
the client automatically loses the game.

#### Robustness
The server should keep running and keep every game ticking when a client:
- sends a malformed or unknown line, an invalid action
- sends more than one `INPUT` per tick
- connects and never sends anything
- disconnects at any point in time, including during matchmaking or in the middle of a game

A bot that disconnects while waiting in the matchmaking queue is removed from the queue.

### Leaderboard
After every game, the server updates both bots' wins/losses/draws and their elo ratings.
We will be using an elo system based off chess which you can read about 
[here](https://en.wikipedia.org/wiki/Elo_rating_system).

Concretely, you just need to implement this:
```math
expected_a = \frac{1}{1 + 10^{\frac{(elo_b - elo_a)}{400}}}
```
```math
elo_a' = elo_a + 32 * (score_a - expected_a)
```


where `score_a` is 1 for a win, 0.5 for a draw and 0 for a loss (and likewise for b). 
Both bot ratings must be updated together, that is, a `LEADERBOARD` request 
should not see one bot's new ratings alongside the other bot's old rating.

The leaderboard should be persistent and live through server restarts, this
implies that your server should serialize/deserialize the current leaderboard
state to a file on disk.

### Game Traces
Just like in project 5, the server should support the flag `--trace-dir <dir>`.
After each finished game, the server should write the applied actions to 
`<dir>/<game-id>.txt` in the same format as in project 5's multiplayer format.
The first line is player 0's applied actions and the second line is player 1's
applied actions. `<game-id>` must be a unique name, it is up to you how to implement
the game id naming. These traces would be used for grading.

## Command Line Interface
For your reading convenience, the programs should support the following flags:
```shell
tetris-server --resources <dir> --port <port> --mode <multi-process|threads|async>
              --trace-dir <dir> --max-game-ticks <n>

tetris-client --server <host:port> register --username <name>
tetris-client --server <host:port> leaderboard
tetris-client --server <host:port> matchmake --username <name>
              --resources <dir>
```

## Part 0: Google Cloud Compute Engine and testing
For initial testing, it is recommended to test everything on local host first.
After you are confident your solution works on localhost, you should then test 
your solution on the google cloud compute engine. You will be required to profile
your solutions on the google cloud compute engine anyways.

You should create a minimum of 2 VMs on the same VPC. 
One VM should run the server and the remaining VMs should run the clients.
Of course, you can also run the client locally on your machine but it would be
preferrable to run the client on a VM in the same VPC instance as your connection
to the GCE VPC might be slower. More instructions and a tutorial of how to set this up are in part 5.

## Part 1: Networked client
Implement `tetris-client`. Your bot from project 5 should not need to change at
all, although you might want to add dynamic just-in-time exploration pruning
as mentioned earlier. The in-process harness from part 5 should be replaced with
a harness that sends the bot's messages over a socket.

An example structure should roughly include:
```rust
// Connection to server
pub struct Client {}

impl Client {
  // Some connection logic here
  ...
  pub fn register(server_addr: &str, username: &str) -> io::Result<Self>;
  pub fn matchmake(&mut self) -> io::Result<GameConnection>;
  pub fn leaderboard(&mut self) -> io::Result<Leaderboard>;
}

impl GameConnection {
  pub fn play<B: MultiPlayerBot>(self, bot: B) -> io::Result<GameResult>;
}
```
### Requirements for part 1
1. You client follows the client protocol exactly.

## Part 2: Multi-threaded server
Implement `tetris-server --mode threads` using OS threads (`std::thread`) and 
whatever synchronization primitive you deem necessary (again this will be placed
into your design document). There are no constraints on how you map threads to
work. For example, you might choose to spawn a thread per game/connection or you
might choose to use a thread pool. You should however, think about how to make
your server scalable with respect to the number of client connections. In part 5,
we will be stress testing each server implementation with a lot of client threads
hence you should design the server with scalability in mind.

### Requirements for part 2
1. Your server follows the server protocol exactly.
2. There should only be one process for the server, no additional processes can be created. All additional work should be done using threads.
3. The game traces written by your server replay correctly with our solution.

## Interlude: Testing
At this point, you should now be able to test your solutions. We recommend
testing both parts 1 and 2 together before proceeding to the rest of the parts.

## Part 3: Multi-process server
Implement `tetris-server --mode multi-process`. The main server process handles
registration, leaderboard and matchmaking. For every game, it spawns a new child
process (for example with `std::process::Command`) which runs the game session.
When the game ends, the child process will report the result back to the main
server process so that the leaderboard can be updated. How it does that 
(pipe, stdout, socket, ...) is completely up to you and you should explain your
choice in your design document. Brownie points if you try them all and note down
what you observed.

### Requirements for part 3
1. Your server follows the server protocol exactly.
2. All concurrency must be done with processes. Threading of any form is not allowed.
3. The game traces written by your server replay correctly with our solution. 

## Part 4: Async Server
Implement `tetris-server --mode async` using the async/await paradigm. We recommend
using [tokio](https://tokio.rs/), though you are of course free to use any async
runtime. However, it is recommended that your implementation should never block
the runtime. This means that you should not use blocking socket calls, holding
`std::sync::Mutex` across an `.await` and so on.

### Requirements for part 4
1. Your server follows the server protocol exactly.
2. Your server implementation should use the async/await paradigm and should not block the runtime.
3. The game traces written by your server replay correctly with our solution.

## Part 5: Experiments on the Google Cloud Compute Engine
Now that you have implemented all three concurrency models (multi-process, 
multi-threaded and async), we will now be evaluating their real world 
performance under scaling load. You will be deploying your server to a Google 
Cloud VM, flood it with concurrent games from separate client VMs, collect 
empirical metrics, and analyze the findings in a final report.

### Setting up the testbed
(Warning: this might take some time. We recommend having one teammate do this.)

For standardization, you should create a Debian `c4d-highcpu-2` instance for both the
server and the clients. Both VMs should belong 
on the same VPC subnet of the zone of your choice (again, you should state what 
zone you chose).

You may find the following resources helpful:
- https://docs.cloud.google.com/compute/docs/instances/create-vm-specific-subnet
- https://www.skills.google/focuses/19162?parent=catalog (Complete up to task 3)

It is important that both VMs are on the same zone! It is possible to create a 
subnet where VMs in different zones can still communicate, however it is possible
that the network latency might be so high that your bots will never actually get
to play the game.

Once you have set up the VMs, you should measure the ping by running the bash 
command below from the client VM:
```shell
ping -c 10 <server-VM-ip>
```

The RTT should consistently be below 1.0ms.

### Game Quality of Service

#### Tick rate
Our tetris game is supposed to tick at 60Hz. With a handful of games, your server
should hit this almost exactly. As the number of concurrent games grows, the
server has more work to, and more threads/processes or tasks competing for the
CPU and the memory subsystem, so ticks might start to fire late and the interval
between ticks might now spread out. The tick rate can thus act as an approximation
for our game's "quality of service".

To measure the tick rate, you should record a timestamp `t_k` for every tick `k`.
The timestamp should be taken immediately after the tick loop wakes up for tick
`k` before draining the input slots or doing any other work. From these timestamps,
we can then compute the `tick_interval`: $i_k = t_k - t_{k-1} \forall k >= 1$. 
This value should be closed to $T = \frac{1}{60s} = 16.67ms$ the tick rate.
We can also compute the `tick_lateness`: $l_k = t_k - (t_0 + k \times T)$ which 
measures how far behind schedule tick `k` fired. This metric captures drift that
accumulates over time.

There are some pitfalls that you should be aware of. Firstly, since we are running
the programs on a virtual machine, our VM clocks might get adjusted. Thus, you
should use `std::time::Instant` which is monotonic and will never jump backwards.
Next, your measurements should not change what you measure! For example, you should
not write to a file or stdout on every tick as that can quickly accumulate as
the number of concurrent games increases. Instead, you should keep the tick
timestamps in memory, for example in a `Vec<u32>`, a prefilled array up to the
maximum game ticks or a histogram. Once again, this is up to you (and for you
to justify in your design document).

Your server should now support a `--tick-stats <dir>` flag. Every finished game
writes to the `<dir>/<game-id>.txt`, which contains one line per tick `k >= 1`
of the form:
```
<k> <i_k in microseconds> <l_k in microseconds>
```

#### Matchmaking queue times
Two more metrics we can use for the game's quality of service is matchmaking time
and fairness/fun. A matchmaking algorithm that only matches bots in a FIFO order
might not lead to a very fun experience (pretend the bots are human players) but
may minimize queue times. On the other hand, a matchmaking algorithm that tries
its best to only match bots close in elo rating might result in miserable queue
times for highly rated bots (once again, pretend they are challenger/radiant/{insert
favourite your game} rank players).

You will need to measure queue times and fun. Queue time is pretty simple to 
measure. Fun is clearly more subjective and intentionally left open ended, and
you should find some way to quantify fun as a scalar value. For part 5, you are
expected to write a matchmaking algorithm that is not plain FIFO that tries to
optimize for better queue times and fun. For fun, you might perhaps
consider trying to ensure that bots have as close to a 50% winrate as possible.
Go wild! But you will be expected to detail your design and rationale in the
final report.

### Setting up a load generator
To stress test the server, you will create a `load-generator` program. This 
runs on the client VM and launches multiple instances of `tetris-client` with 
unique usernames and (possibly) different bot implementations. You are free to
implement `load-generator` however you wish. It could be as simple as a bash 
script, a python script or a rust program but we recommend you to implement the 
`load-generator` using `tokio` instead. However you implement it, your workload
must satify the following conditions: 

Firstly, after fixing your workload distribution, your `load-generator` should 
accept an integer input `N` that determines how many bots are in your server.

Secondly, your workload's duration should span at least 30 minutes. During the
workload duration, bots should queue up to find matches. After each bot is done
with its game, it should rejoin the queue after some time. You are expected to
find an appropriate probability distribution that models bot arrival timings.
Your chosen probability distribution should result in visible server load as
the number of bots in the server increases. Put simply: if there are (for 
example) 100,000 bots in the server and only 5 queuing at a time, you are not
doing it right! A reasonable number is that close to 80% of your total bot population
should be actively playing (or looking for) games at any point in time. After 
all, we wish to study our game server under some form of load!

Thirdly, it is probably best to have several "weaker" or "different" versions
of your bot. You can achieve this by changing weights assigned to different
positions, reducing the depth of the bot's search tree and so on. This allows
you to test bots of "truly different" skill, as opposed to just running a lot of
copies of the same bot, which may result in lots of ties and a poor way to
determine the effectiveness of your matchmaking system. It might also be wise
to split up the group work such that you have vastly different bots, this way
you can directly measure the elo of different strategies.

There are some benchmarking pitfalls you should be aware of. Your load generator
should not run client sequentially like waiting for client `n-1` to finish before
starting the next client. All `N` clients should be concurrently running at the
same time!

Since you are in groups, you should definitely pool your VM instances to work on the 
project. For example, one member can use the VM for the server, and the rest of
the members can use their VM instances to launch 4 concurrent `load-generator`
programs. This is because the client VM instance is actually likely to be the first VM to suffer a slowdown (before some server concurrency types)!

Finally, please remember to **turn off** your VMs when you are not using them! 

### Measurements
After you have gotten the load generation working, and validated that your server
is indeed handling up to `N` concurrent games at a time, it is time to measure!
You should vary `N` as follows: 10, 100, 500, 1000, 2000, 5000, 7500, 10'000 up until 
some number where every concurrency paradigm starts slowing down significantly.

Deriving the upper bound value of `N` while respecting the constraints of your 
student budget can be done in a more systematic manner. For example, only start
profiling when you have tested the correctness of all your programs on your local
machine. Next, until you have derived what the upper bound of `N` is, you definitely
do not need to run your workloads for 30 minutes! You could use a simple load generator
that always spans `N` concurrent clients to first identify the maximum load your server
can take, then double `N` and use that as your upper bound. Finally, since you
are working in groups of 4, you have 4 times the student credits!

After deriving the upper bound for `N`, for each `N` metric, you should (at least) measure the following:

**Memory**: the server's memory usage as the number of concurrent games grows.
For the multi-threaded and async-await paradigm, this is straight forward
because all concurrency lives inside a single PID. For the multi-process 
server, this is trickier because each spawned process has a different PID. You
are expected to detail your memory measurement methodology in your design document.
You might find the following references very helpful:
- https://blog.dnmfarrell.com/post/how-much-memory-is-my-program-really-using/
- https://docs.kernel.org/filesystems/proc.html

As you begin to measure, you might now choose to optimize parts of your server. 
Could you reduce the memory usage for your server?

**CPU Utilization**: I recommend using `pidstat` which you can obtain by 
installing `sysstat`. You can then use its `-C` flag to track all tetris-server
processes.

**Game Quality of Service**: How do the tick timing, lateness, queue times and
fun rating differ as `N` increases? Does the concurrency paradigm affect these
values?

This section is intentionally left open-ended. You should detail your measurement
methodology in the final report.

### Requirements for part 5
Your final report (which includes the design document) should (at minimum) 
contain the following information:
1. Design: Briefly outline your chosen design for the 3 different concurrency 
   paradigms and any relevant synchronization. For example, what synchronization
   constructs did you use for the matchmaking? Did you parallelize your 
   matchmaking (was it worth it)? How did you ensure that the leaderboard stays consistent? Did
   you use mutexes/semaphores/barriers/atomics for any part of the design? Why
   or why not? Which concurrency paradigm was easiest to design and implement?
   What did you decide on for your matchmaking algorithm? How did you choose
   to quantify the game's fun value? If there are any more design points you
   had considered, feel free to add them.
2. Setup: the VM type and region, where clients ran (and how many VMs for the clients), and how many clients did you run up till?
3. Methodology: how did you model your workload (and why)? How did you measure each quantity (
   memory, cpu utilization, game qos ...) and any other measurements you were
   interested in?
4. Results: Graphs or tables for each measurement for each paradigm that clearly
   demonstrate a point. Figures/graphs/tables that do not contribute a lesson
   are likely not worth including.
5. Analysis: Compare the three paradigms. Which used the least memory? Which
   had the best game quality of service? Are these limitations fundamental to
   the concurrency paradigm? Are there any bottlenecks that you may not have
   accounted for? Your claims should be supported with your measurements or with
   profiling using the approaches you have learnt in the discussion sessions,
   you are expected to do some profiling to identify bottlenecks within the
   concurrency paradigms. You may need to identify more relevant metrics to 
   measure to ascertain the bottlenecks.
6. Optimizations: Based upon your measurements, did you try any further 
   optimizations? Could you further minimize your server's memory usage? 
7. Multiplayer bot: For your bot, have you made any improvements to it since
   problem 5? Do your stronger bots always beat "slightly weaker" bots all the
   time? Is the elo system we used the best fit for Tetris?

Your final report should conclude with a justification for which paradigm you
think is most appropriate for a tetris server that can handle up to a million, or more, (
feel free to run up to that many as well) concurrent clients under the protocol
we have chosen. Would your choice change if you had to implement a more realistic
server netcode (such as if you could build upon UDP)? Would your choice change if your server actually had to run its own bot processes? How so? What complications would arise if you wanted to support more regions around the world? (Hint: you will need more server instances, and now you have to handle state consistency, what else?)

### Grading Overview

As a quick summary, your grade will be determined via autograders that test the
correctness of your code and the quality (not quantity) of your report. Roughly
40% of the assignment grade will be for the tests and the remaining 60% is for
the quality, effort and creativity of your report. 

Please do not submit AI generated text as a real human (your fellow 
undergraduate/graduate student) will be reading and grading your report.

Lastly, please remember to **turn off your VMs** when you are not using them!

## Part 6: Bot competition
This is optional for extra credit and for fun. Each group's bot submission will
enter a competition with all other group's bots! The top performing groups will
receive extra credit. Clearly indicate in your report what your best bot submission is, if you have several (which you should).

### Requirements for part 6
May the best bot win!
