# Write up

Amy Chan (hc699), Daniel Tunyan (dt586), Zijian Zhou (zz986)

1. Architecture:  
* Describe the modules you wrote and any important structs or traits.  
* Describe how they interact and any invariants you maintain between them.  
2. Implementation:  
* Describe any interesting algorithms you use or otherwise creative or non-obvious implementation decisions.  
* Explain where your code has performance bottlenecks and how you identified them. Profile your code to support your argument.  
* What was your bot's algorithm? If you read anything which inspired it, please cite it (just a link and brief description of what you used from the resource is fine).  
3. Testing:  
* Describe how you tested your design.  
* What parts of your project did you devote more or less verification effort towards?  
4. Work Credit: If you worked in a group, say who did what.  
5. Known Issues: If there is something you know doesn't work, describe it here.  
6. AI Usage: If you used any AI tools describe how you used them. We are curious how you use the tools, especially given the limiting AI policy.  
7. Meta Comments: Write any opinions on the assignment. Some things we are curious about are:  
* How long did you spend on the assignment, which parts took the longest?  
* What did you like and dislike about the assignment, why?  
* Is there anything you'd like to change about the assignment?

# **Part 1: Single Player Tetris**

There are 5 modules for this part: bag\_randomizer, board, manager, setting, and tetromino.

## **Manager**

manager is the central part.

The struct GameManager is the most important structure in this module. It has these fields:

* rx and tx are used to communicate with other threads, so that other threads can send commands (from user input or files) and receive results from the manager. tx will only send a result back when the manager receives TetrisAction::S.  
* time is what we call a frame or tick. gravity, gravity\_decrease, and lock\_delay are configurations read from config.json.  
* board is implemented as a 2D vector rather than a 2D array because the width and height are read from config.json, meaning they are not determined at compile time.  
* bag\_randomizer is used to generate the next tetromino. curr\_pos and curr\_tetromino represent the current state of the tetromino. lines\_cleared and prev\_outcome are helpful for communication and debugging.

### **Important Methods**

* **new()**: Used to generate a new manager.  
* **show(), show\_with\_tetromino(), show\_as\_string()**: Used for debugging.  
* **run()**: Starts running an infinite loop. The manager will continuously receive commands (i.e., TetrisActions) to decide the next move. When a TetrisAction is not a special command (TetrisAction::S to show the board or TetrisAction::Q to exit manually), the manager will call step(), which performs the next move of the tetromino. step() will return a StepOutcome structure, which records how many lines are cleared, whether the tetromino has topped out, and whether the tetromino is locked in this step. If the tetromino has topped out, the game is over, and the infinite loop breaks. If the tetromino is locked (but has not topped out), the manager will generate the next tetromino and reset time (tick).  
* **to\_board\_state()**: This is a function for Part 2\. Because our board is a 2D vector rather than a 2D array (the bot needs a 2D array to decide the next move), we need this function for board conversion.

## **Board**

Board is the most important struct in this module.

### **Fields**

* width and height: Width and height of the board.  
* grid: A 2D vector (Vec\<Vec\<CellState\>\>).

### **Important Methods**

* **new()**: Receives the width and height and creates a 2D vector.  
* **print(), print\_with\_tetromino(), as\_string(), as\_string\_with\_tetromino()**: Used for debugging.  
* **is\_empty()**: Checks whether a position is valid (not out of bounds) and empty. GameManager calls this function to determine whether the tetromino can make the next move.  
* **elimination()**: Clears full rows and returns how many rows are cleared.  
* **add\_garbage\_row()**: When your component clears lines, this gives you a challenge.  
* **is\_topped\_out()**: Checks whether the board has topped out.  
* **insert()**: Used to lock a tetromino.

## **Tetromino**

The struct Tetromino is the most important struct in this module.

### **Fields**

* ttype: Tetromino type.  
* rotation: Rotation (i.e., O, R, T, L).

### **Important Methods**

* **new()**: Spawns a new tetromino.  
* **state()**: Returns the current state. It is implemented using a lookup table in setting.  
* **peek\_rotate()**: Determines what the tetromino's state would be if it performed this rotation. The manager calls this function to check whether the rotation is valid. If the rotation is not valid (even with wall kicks), the manager won't rotate the tetromino. Otherwise, the manager will rotate the tetromino (just changing the rotation field, which is very fast\!).  
* **rotate()**: The manager calls this method to rotate the tetromino. It changes the rotation field.

## **Setting**

It reads configurations from config.json and stores the result in a global variable: pub static SETTINGS: LazyLock\<Settings\>.

It uses LazyLock because the resource directory is unknown at compile time.

### **Important Methods**

* **state() and wall\_kicks()**: Return states and wall kicks. They are implemented using lookup tables.

## **Bag Randomizer**

This is the bag randomizer the professor wrote.

Part 2: Single Player Bot

The functionality for the single-player bot code is in [bot.rs](http://bot.rs). We implemented a SimulatorBot class that implements the SinglePlayerBot trait as requested. The overall architecture is to have the main thread generate all valid moves at a given time step, place these “Jobs” onto a thread-safe queue, and have a thread pool of workers that each compute the landed position of the candidate block and apply the heuristic eval function, sending the result back to the main thread, which then selects the correct move after all paths have been computed. Essentially, we parallelise the path evaluation over many threads. 

We had 3 interesting design features to achieve this. Firstly, we passed each thread an Arc\<RwLock\<BoardState\>\>. This enforced thread safety by ensuring that the board state is not altered while the worker threads are computing the evaluation function. Strictly speaking, we didn’t need to use an RwLock (which incurs performance overhead), as the main thread sleeps until all workers are done reading the board; however, in future designs, we may wish to relax this constraint to have a dynamically changing board. Secondly, we passed each thread an Arc\<Mutex\<SpmcQueue\>\>, which is a thread-safe job queue for the main thread to queue the valid rotations/horizontal displacements. Each of the worker threads loops on this queue (waiting with a condvar) until the main thread has enabled the shutdown member variable. This design ensures thread safety via the Mutex. The alternative would have been to utilise a third-party lock-free queue, but performance gains do not appear clear/necessarily present. Finally, we used a standard mpsc queue for the producer to return (job\_id, score) tuples to the main thread. The main thread will block until it has received all outgoing jobs, then select and apply the best move.

Each worker takes the provided job/configuration to check and computes where the candidate block would land. Based on the position of the landed cells, it then computes the evaluation function. Briefly, our evaluation function simply computes a score based on the number of bubbles filled below the peak, with deeper bubbles weighing more. Additionally, we penalise block placements that trap bubbles underneath the landed block. We came up with this through our limited knowledge of tetris and pointers from the Github readme.

# **Part 3: Multiplayer Tetris**

There are three pieces to this part: the multiplayer module (the two-board simulator and garbage engine), the multiplayer additions to bot (the MultiPlayerBot trait and the two bots), and the driver/CLI in main. The key design decision is to reuse the single-player GameManager from Part 1 rather than reimplementing the rules: each player owns a GameManager, and the multiplayer layer advances them in lockstep through step() — which was refactored out of run() for exactly this purpose — and resolves garbage between frames.

## **Multiplayer**

multiplayer is the central part.

The struct Player wraps one player's state. It has these fields:

* game: The single-player GameManager for this board. Its board field is public so the multiplayer layer can add garbage rows directly.  
* garbage\_queue: A VecDeque\<GarbageLine\> of garbage that has been sent to this player but not yet applied. Garbage is stored without its hole column; the column is computed on the fly when the block lands.  
* garbage\_rng: A per-board Xoshiro128PlusPlus seeded from config.json. It is called once per aligned block of garbage (not once per row) to choose the shared hole column, which is what makes our output match the staff solution.  
* topped\_out: Whether this player has lost.

### **Important Methods**

* **apply\_garbage\_row()**: Adds one garbage row to the bottom of the board (via Board::add\_garbage\_row, which shifts every row up) and returns whether that pushed a cell to or above row height, i.e. whether the player topped out.

The struct MultiplayerManager drives the two boards. It has these fields:

* players: A fixed array [Player; 2].  
* garbage\_queue\_time: The timer (in ticks) tagged onto newly sent garbage, read from config.json.

### **Important Methods**

* **new() and make\_player()**: Build the two independent players, each with its own board, bag randomizer, and RNG. The rx/tx channels handed to GameManager::new are throwaway channels, because multiplayer drives step() directly instead of the channel-based run() loop.  
* **tick()**: Advances both boards by one frame — it steps player 1 and player 2, then calls exchange\_garbage() with the lines each cleared and whether each locked a piece this tick.  
* **step\_player()**: Steps one player's GameManager by a single action and returns (lines cleared, locked this tick). If the step reports a top-out (or errors), the player is marked topped\_out and is skipped on future ticks.  
* **exchange\_garbage()**: The garbage-resolution sequence run after every tick (described below).  
* **apply\_ready\_garbage()**: Applies every timed-out block at the front of a player's queue to the bottom of their board, using one shared hole column per block, and stops early if the player tops out. It is only called on a tick where that player locked a piece.  
* **topped\_out() and boards()**: Report the two top-out flags and convert both boards to BoardState for the bots.  
* **garbages()**: Meant to hand each bot its pending garbage queue, but currently unimplemented (todo!()); see Known Issues.

Two free helper functions support the queue arithmetic: **pending\_rows()** sums the rows in a queue, and **cancel\_oldest()** removes the n oldest rows from the front, splitting a block if only part of it is cancelled.

### **The Garbage Algorithm**

exchange\_garbage() implements the spec's post-tick sequence. Let l1 and l2 be the lines each player cleared this tick, and g1 and g2 the rows already pending in each player's queue. Each player sends s = max(l - 1, 0) rows, so a single-line clear sends nothing while a Tetris (four lines) sends three. A player's send first cancels their own incoming garbage — the oldest min(s, g) pending rows are removed from their queue — and only the remainder, max(s - g, 0), is pushed onto the opponent's queue tagged with the garbage\_queue\_time timer. Cancelling before sending keeps the two directions independent and symmetric.

Ordering matters. After the send/cancel step, ready garbage (timer 0) is applied only to a player who locked a piece on this tick; this mirrors the spec change “have garbage applied only after a piece locks” and is gated by the locked flag that StepOutcome now carries. Finally, every timer in both queues is decremented by 1 (saturating at 0), so untriggered garbage keeps counting down and lands on a later lock. Because add\_garbage\_row() shifts the whole stack up, applying garbage can itself push a cell into the spawn buffer and top a player out; once that happens, no further garbage is applied to them.

## **Multiplayer Bots**

The MultiPlayerBot trait (in bot) extends the single-player interface: get\_move() now receives both players' BoardState and both players' pending garbage (&[GarbageLine]). GarbageLine simply stores num\_rows\_to\_create and ticks\_till\_applied. We implemented two bots:

* **GoodMultiBot**: Wraps the single-player SimulatorBot and plays its own board with the same parallel search, ignoring the opponent's board and the garbage queues for now.  
* **BadMultiBot**: Always hard drops (TetrisAction::H), so it tops out quickly and gives the good bot an easy opponent.

## **Driver and CLI**

multi\_player() in main reads the two input files, zips their non-whitespace characters, and calls tick() once per pair so the boards advance in lockstep. It then prints both boards side by side, separated by four spaces (player 1 first), truncated to SPAWN\_BUFFER + height = 22 rows so that any garbage-induced extra height is cropped back to the visible grid. simulate\_multi\_bots() is the harness behind --trace-bot-run: it loops until a player tops out, asks each bot for a move, ticks, and writes each bot's chosen action to its trace file, while --list-bots prints the bot names.

## **Testing**

We tested multiplayer at two levels.

The garbage engine is unit-tested in tests/multi\_test.rs, which drives exchange\_garbage() directly (rather than playing full games) so that each rule can be checked in isolation; small helpers age the queues and inspect the boards through the public player fields. The cases cover:

* a multi-line clear sends l - 1 rows, while a single-line clear sends nothing;  
* a send first cancels the sender's own pending garbage;  
* freshly sent garbage is not applied on the same tick;  
* a timed-out block lands with one shared hole column;  
* garbage tall enough to reach row height tops a player out; and  
* a hard drop locks pieces on both boards.

End-to-end behaviour is checked by the runt CLI tests in cli-tests/multi-player, which feed two input files through the real binary and diff the printed boards against a reference. The two cases, no-garbage-yet and garbage-now, differ only in player 1's final action (E vs H), so together they pin down both sides of the “apply ready garbage only on a lock tick” rule: the queued garbage stays pending when the receiving player does not lock, and lands when they hard drop.

We devoted most of our verification effort to the garbage engine, whose rules (cancelling, timers, lock-gating, and top-out) are the newest and easiest to get subtly wrong; the per-board mechanics are inherited from the single-player GameManager, which is already covered by Part 1's tests.