# Task: extend "finishing comment" feature (id=57)

> Exported from Taskitty at `2026-09-14T13:41:22.134Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-06T21:14:41.059Z
- **Start:** 2026-09-08T08:00:00.000Z
- **Due:** 2026-09-16T17:00:00.000Z
- **Tags:** Improvement
- **Members:** @Rainer

## Description

.. so it matches the features better from the unity version we had, here is the code from the "Reflections" Window:
using UnityEditor;
using UnityEngine;
using UnityEditor.AnimatedValues;

namespace URage.Taskitty
{
	public class UR_TkReflectionsEditorWindow : EditorWindow
	{
		string cause;
		string solution;
		UR_TkTask task;
		string todo;
		string trouble;
		string learning;
		string other;
		bool createBlogPostFromTaskAndReflections = true;
		bool createFollowUpTask;

		AnimBool showCause;
		AnimBool showSolution;
		AnimBool showTroubles;
		AnimBool showLearnings;
		AnimBool showTodos;
		AnimBool showOther;

		Vector2 scrollPos;
		bool alreadyCoveredInTask;

		public static void ShowWindow(UR_TkTask task)
		{
			var window = GetWindow<UR_TkReflectionsEditorWindow>("Reflections");
			//window.minSize = new Vector2(400, 400);
			window.task = task;
			window.InitializeAnimBools();
		}

		void InitializeAnimBools()
		{
			showCause = new AnimBool(true);
			showSolution = new AnimBool(false);
			showTroubles = new AnimBool(false);
			showLearnings = new AnimBool(false);
			showTodos = new AnimBool(false);
			showOther = new AnimBool(false);

			showCause.valueChanged.AddListener(Repaint);
			showSolution.valueChanged.AddListener(Repaint);
			showTroubles.valueChanged.AddListener(Repaint);
			showLearnings.valueChanged.AddListener(Repaint);
			showTodos.valueChanged.AddListener(Repaint);
			showOther.valueChanged.AddListener(Repaint);
		}

		void OnGUI()
		{
			if (task != null)
			{
				EditorGUILayout.Space();
				GUILayout.BeginHorizontal();
				GUILayout.Label("Finished:", EditorStyles.boldLabel);
				GUILayout.Label(task.Name);
				GUILayout.FlexibleSpace();
				EditorGUILayout.EndHorizontal();
				EditorGUILayout.Space();
				EditorGUILayout.HelpBox("Help Taskitty to improve Progress Reports by reflecting on your finished tasks.\nThis can be used for more in-depth reports like Dev Logs.", MessageType.Info, true);

				EditorGUILayout.Space();
				DrawCollapsibleSection("☑ Cause	- What was the reason that led to this task?", ref cause, showCause, ref showSolution, ref showTroubles, ref showLearnings, ref showTodos, ref showOther);
				DrawCollapsibleSection("☐ Solution	- What did you do to solve it?", ref solution, showSolution, ref showCause, ref showTroubles, ref showLearnings, ref showTodos, ref showOther);
				DrawCollapsibleSection("☐ Troubles	- What things did you struggle with the most?", ref trouble, showLearnings, ref showTroubles, ref showCause, ref showSolution, ref showTodos, ref showOther);
				DrawCollapsibleSection("☐ Findings	- What were the pitfalls and lessons you learned?", ref learning, showTroubles, ref showLearnings, ref showCause, ref showSolution, ref showTodos, ref showOther);
				DrawCollapsibleSection("☐ Todos	- What could still be improved?", ref todo, showTodos, ref showTroubles, ref showCause, ref showSolution, ref showLearnings, ref showOther);
				DrawCollapsibleSection("☐ Other		- Anything else?", ref other, showOther, ref showCause, ref showSolution, ref showTroubles, ref showLearnings, ref showTodos);
				
				var nothingSelected = !showCause.target && !showSolution.target && !showTroubles.target && !showLearnings.target && !showTodos.target && !showOther.target;
				if (nothingSelected)
				{
					GUILayout.FlexibleSpace();
				}
				createBlogPostFromTaskAndReflections = EditorGUILayout.ToggleLeft("Create a Blog Post", createBlogPostFromTaskAndReflections);
				createFollowUpTask = EditorGUILayout.ToggleLeft("Create a Follow-up Task", createFollowUpTask);

				EditorGUILayout.Space();
				string buttonText = "Save + Close";
				if (GUILayout.Button(buttonText, GUILayout.Height(25)))
				{
					SaveReflection();
					CreateFollowUpTask();
				}
				EditorGUILayout.Space(2);
			}
		}

		void DrawCollapsibleSection(string label, ref string text, AnimBool showGroup, ref AnimBool hideGroup1, ref AnimBool hideGroup2, ref AnimBool hideGroup3, ref AnimBool hideGroup4, ref AnimBool hideGroup5)
		{
			bool newShowGroup = EditorGUILayout.Foldout(showGroup.target, label, true);
			if (newShowGroup != showGroup.target)
			{
				showGroup.target = newShowGroup;
				if (newShowGroup)
				{
					hideGroup1.target = false;
					hideGroup2.target = false;
					hideGroup3.target = false;
					hideGroup4.target = false;
					hideGroup5.target = false;
				}
			}

			if (EditorGUILayout.BeginFadeGroup(showGroup.faded))
			{
				if (showGroup.faded > 0f && showGroup.faded < 1f)
				{
					Repaint();
				}
				EditorGUILayout.BeginVertical("box", GUILayout.ExpandHeight(true));
				alreadyCoveredInTask = EditorGUILayout.ToggleLeft("I've already covered this in the Task", alreadyCoveredInTask);
				scrollPos = EditorGUILayout.BeginScrollView(scrollPos, GUILayout.ExpandHeight(true));
				text = EditorGUILayout.TextArea(text, GUILayout.ExpandHeight(true));
				EditorGUILayout.EndScrollView();
				EditorGUILayout.EndVertical();
			}
			EditorGUILayout.EndFadeGroup();
			EditorGUILayout.Space();
		}

		void SaveReflection()
		{
			Debug.Log("Issue: " + cause);
			Debug.Log("Fix: " + solution);
			Debug.Log("Improvement: " + todo);
			Debug.Log("Notes: " + other);

			if (createFollowUpTask)
			{
				CreateFollowUpTask();
			}

			Close();
		}

		void CreateFollowUpTask()
		{
			Debug.Log("Follow-up task created.");
		}
	}
}

## Comments (1)

> **Rainer** — 2026-09-10T12:54:50.893Z
> Cause: The old Unity Taskitty had a Reflections window when marking tasks complete; the Rust port needed the same feature so Progress Reports can benefit from structured retrospection on finished work.
> Solution: Ported the panel to the desktop UI in a previous session; this work makes it work through the local API: new POST /v1/tasks/{id}/reflections endpoint (src-tauri/src/api.rs) composes the filled sections into "Title: text" lines as one card comment, optionally creates the follow-up card (description from Todos/Other) and saves a blog draft note. Added the reflections command to both CLI clients (taskitty-launcher.cjs + taskitty.ps1), the npm script taskitty:reflections, and updated SKILL.md's finishing-comment convention to this structure.
> Troubles: PowerShell treats an unquoted @file payload as splatting (must be quoted in PS; fine via npm/cmd). A dollar-paren subexpression inside a double-quoted inline arg gets expanded by PowerShell before the CLI sees it - long or special-character section text belongs in @file payloads. Nested double quotes inside a subexpression also broke the ps1 output line, fixed by building the string with variables.
> Findings: Omitting a section via API is equivalent to the UI covered-in-task toggle. The endpoint requires at least one filled section (400 otherwise). Verified live after a release build: fixture-card E2E through both CLI clients - comment composition order/format, follow-up card with Todos description, blog note title/content, error case - then all test artifacts cleaned up.
> Todos: Wire Progress Report generation to consume the structured sections; consider a reflections entry point in the desktop app context menu.
> Other: The UI panel itself was verified by CDP E2E in a previous session (.tmp_pw/reflections.cjs); this session covers the API/CLI side.

