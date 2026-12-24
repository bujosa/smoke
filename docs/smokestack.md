<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../brand/smokestack-dark.svg">
  <img src="../brand/smokestack.svg" alt="Smokestack" width="420">
</picture>

# Smokestack, the application framework of Smoke

Smokestack turns models into the internal tool you would otherwise write by hand: accounts, permissions, an HTTP API, lists, forms and a page frame. You say which models a person works with, and Smokestack writes ordinary Smoke source before the compiler checks your program. Every target compiles that source, and you can read it or take it over at any time.

```sh
smoke new smokestack workshop
cd workshop
smoke dev
```

Open `http://localhost:3000`. The first account you create is the administrator, so create it before you give anybody the address.

## An app in one file

```smoke
enum JobStatus { Open, InProgress, Done }

model Client {
  id: String
  name: String
  @unique email: Option<String> = None
}

@timestamps
model Job {
  id: String
  title: String
  @ref(Client) @index client: String
  @ref(StackAccount, set_null) @index assignee: Option<String> = None
  status: JobStatus = JobStatus.Open
  hours: Float where hours >= 0.0 = 0.0
  due: String = ""
}

app Workshop {
  title "North Workshop"
  accent "#0F766E"
  resource Job { columns client, status, assignee, due }
  resource Client
}
```

That program has:

- A first-run page, sign-in, a **Team** page to add and remove people, and an account page to change the password and sign out.
- For each resource, a list with search, a filter by its first enum field, pages of 25 and live updates; a form to create, edit and delete; and on the page of a client, its latest jobs.
- The same operations as an HTTP API with OpenAPI at `/_smoke/docs`.
- A test, run by `smoke test`, that calls every operation without a valid session and expects `401`.

It runs as a JavaScript server (`smoke dev`, `--target server` or `--target postgres`) or as one native binary with the pages inside (`--target c`), on SQLite or PostgreSQL.

[`examples/taller.smoke`](../examples/taller.smoke) is a complete app in Spanish with a page of its own.

## The `app` block

A project has one `app` block, in any module.

| Option | Meaning | Without it |
| --- | --- | --- |
| `title "..."` | Name of the app | The name of the block |
| `lang "en"` or `"es"` | Language of every text and of the document | `"en"` |
| `accent "#0F766E"` | Color of buttons, links and focus. Smokestack picks a readable text color and a lighter shade for dark mode | Black on white, white on black, and an orange focus ring |
| `link "Reports" -> "/reports"` | One more entry in the navigation, for a page of yours | |
| `resource Model { ... }` | A model people work with | |

The navigation follows the order of the block. `/` shows the first resource.

| Resource option | Meaning | Without it |
| --- | --- | --- |
| `title "Jobs"` | Plural name. The address of its pages and API comes from it | The plural of the model |
| `one "Job"` | Singular name | The name of the model |
| `named_by title` | The `String` field that names a record | `name`, `title` or a similar field, else the first `String` |
| `columns client, status` | Columns after the name, at most six in all | The first four short fields |
| `label due "Due date"` | Text for a field or for an enum value | The name in words |
| `write "admin"` | Who creates, edits and deletes: `"members"` or `"admin"`. Everybody with an account reads | `"members"` |

## What a field becomes

| In the model | In the form |
| --- | --- |
| `String` | Text. The name of the field chooses an email, phone, address or date input, or several lines for notes and descriptions |
| `Int`, `Float` | A number, with an error for anything else |
| `Bool` | A checkbox |
| An enum without payloads | A selection, and a badge in the list |
| `@ref(Model)` | A selection with the names of the records, searchable when there are many |
| `@ref(StackAccount)` | A person of the team |
| `Option<T>` | The same, and it may stay empty |
| `where` | Checked before saving, with a message that names the field |
| `@unique` | Checked before saving: "Another record already uses this value" |
| `@immutable` | Editable only while creating the record |
| A default value | The first value of the form. A `String` without one is required |

The form leaves alone fields that your program fills in: a default such as `now()` or `uid()`, an `@secret` with a default, and types it cannot edit when they have a default. A record that others point at with a plain `@ref` cannot be deleted, and the message says where it is in use.

## The API

The address comes from the title of the resource. `Órdenes de trabajo` lives at `/api/ordenes-de-trabajo`.

| Request | Answer |
| --- | --- |
| `GET /api/jobs?q=&status=&page=1` | `{ items, total, client_names, assignee_names }` |
| `GET /api/jobs/:id` | The record |
| `POST /api/jobs` | The new record. Fields with a default are optional |
| `PUT /api/jobs/:id` | The changed record. Send every field |
| `DELETE /api/jobs/:id` | `true` |
| `POST /api/stack/session` | `{ token, name, admin }` for `email` and `password` |

Send the token as `Authorization: Bearer ...`. Sessions last seven days and live in the database: signing out, removing a person or changing a password ends them at once. The role is read from the database on every request.

Set `SMOKE_AUTH_SECRET` to a random value of at least 32 characters when you deploy, so that sessions survive a restart.

## Your own pages and services

Everything Smokestack writes is available to the rest of your program.

```smoke
service Reports {
  @get "/api/reports/pending"
  fn pending() -> Result<Int, String> uses [auth.user, db.read] {
    let me = stack_member()?     // or stack_admin()? for administrators
    ok(db.count("Job", assignee: Some(me.id), status_ne: JobStatus.Done))
  }
}

view ReportsPage() uses [ui, net, storage.local] {
  state count: Int = 0
  on_mount {
    if let Ok(found) = Reports.pending() { count = found }
  }
  render {
    StackShell(section: "/reports", title: "Reports") {
      Heading("Reports")
      Text("You have {count} jobs to finish")
    }
  }
}

route "/reports" -> ReportsPage
```

- `stack_member()` and `stack_admin()` return the signed-in account or a `401` or `403`.
- `StackShell(section, title)` is the frame of every page. `section` marks the current entry of the navigation.
- To replace a page, declare its route: with `route "/jobs/:id" -> MyJob` in your program Smokestack leaves its own out.
- The services are `JobApi.list`, `by_id`, `create`, `update` and `remove`. In a test, `auth.act_as` signs in with the id of a `StackSession`. The example shows how.
- Import a stylesheet to change the look. The colors are the custom properties that start with `--stack-` on `.smokestack`, and yours come after the ones of Smokestack.

## Eject

```sh
smoke eject            # print the source Smokestack writes
smoke eject --write    # put it in your file, in place of the app block
```

The second form also saves the styles as `smokestack.css` beside the file. It checks the result first and changes nothing when there is an error. From then on it is your code: Smokestack has no runtime and no hidden parts to depend on.

## Limits

- One `app` block and two roles. For rules on single records write a service.
- A form edits one record. Lists inside a record are other models that point at it.
- Renaming a model or a field starts an empty table or column, as in any Smoke program. See `smoke migrate --from`.
- `--target mongo` works, but MongoDB has no links between records: removing a person leaves their id in the records that named them. `--target mysql` compiles and has not been tried with Smokestack on a real server.
- The frame and the forms are styled for the web. `--target mobile` compiles the same pages with the plain look of the mobile components.
- An address that Smokestack uses (`/team`, `/account`, `/sign-in`, `/api`) cannot be the address of a resource. The compiler reports it as `E0054`.
