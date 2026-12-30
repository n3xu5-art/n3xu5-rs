# News

Each file here is one post of our news page. The server shows them at `/news`, newest first, and in a feed at
`/news.atom`. While there is no post, both addresses say "not found".

**A merge makes a post public**, because this repository is public. So nobody merges a post before Nova says yes to
its words. The website shows the post after the next deploy.

## Add a post

1. Make a file with the date and a short name: `2027-02-28-a-short-name.md`. Use small letters, digits and hyphens.
2. Write `# ` and the title on the first line, as plain text. The text follows, in Markdown. Its headings start with
   `##`. Put each paragraph on one line, because the page keeps the line breaks.
3. Start a link to a page of this site with `/`. The feed adds the address of the site.
4. Run `cargo test -p n3xu5-web --test news`. It refuses a file with a bad name, no title or a control character.

Do not change the name of a file after its deploy. The name is the address of the post, and feed readers use it to
know which posts are new. To correct a post, add a line with the date of the correction to its text. Feed readers do not
show that change, so write a new post about an important correction.

A post with a date in the future shows immediately after the deploy. The date does not hold it back.
