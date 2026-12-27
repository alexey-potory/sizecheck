# File size review

Sizecheck helps reviewers decide whether a large source file still belongs together.

## Language

**Line of code**

A source line containing code, including test code or code followed by a comment. Blank lines and lines containing only comments are excluded.

_Avoid_ physical line, nonblank line

**Review threshold**

The number of **lines of code** a file may contain without a **size exception**. Exceeding it calls for review unless an existing **size exception** covers the file.

_Avoid_ hard limit, maximum file size

**Size exception**

Permission for one file to exceed its **review threshold** up to a recorded ceiling. It comes from a **size approval** or the **initial baseline**.

_Avoid_ custom threshold, ignored file

**Size approval**

An explicit decision after review to keep a file together above its **review threshold**, with a reason and an **approved ceiling**.

_Avoid_ last check, measured size

**Initial baseline**

The set of **size exceptions** recorded when adopting size checks for existing files. A baseline entry carries no claim that anyone reviewed the file.

_Avoid_ bulk approval, last scan

**Approved ceiling**

The largest number of **lines of code** covered by a file's current **size exception**. It falls as the file shrinks and can rise only after review.

_Avoid_ previous size, review threshold
